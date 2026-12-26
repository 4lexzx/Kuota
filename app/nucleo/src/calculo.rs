//! Reglas del préstamo.
//!
//! Interés: 5% (configurable) por cada 7 días, prorrateado por día.
//! Reparto: todas las cuotas iguales; la última absorbe los céntimos.
//!
//! Un abono que cubre una cuota se cuenta una sola vez (ver [`repartir_abonos`]).

use crate::dinero::{formatear, redondear};
use crate::fecha::Fecha;

pub const CUOTA_MINIMA: i64 = 10;
pub const MAX_CUOTAS: i64 = 520;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Frecuencia {
    Diaria,
    Semanal,
    Quincenal,
    Mensual,
}

impl Frecuencia {
    pub const TODAS: [Self; 4] = [Self::Diaria, Self::Semanal, Self::Quincenal, Self::Mensual];

    pub fn dias(self) -> i32 {
        match self {
            Self::Diaria => 1,
            Self::Semanal => 7,
            Self::Quincenal => 15,
            Self::Mensual => 30,
        }
    }
    pub fn clave(self) -> &'static str {
        match self {
            Self::Diaria => "diaria",
            Self::Semanal => "semanal",
            Self::Quincenal => "quincenal",
            Self::Mensual => "mensual",
        }
    }
    pub fn nombre(self) -> &'static str {
        match self {
            Self::Diaria => "Diaria",
            Self::Semanal => "Semanal",
            Self::Quincenal => "Quincenal",
            Self::Mensual => "Mensual",
        }
    }
    pub fn leer(s: &str) -> Option<Self> {
        Self::TODAS.into_iter().find(|f| f.clave() == s)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cuota {
    pub numero: i64,
    pub fecha: Fecha,
    pub monto: i64,
    pub interes: i64,
    pub capital: i64,
    pub pagada: bool,
    pub fecha_pago: Option<Fecha>,
    /// Parte de esta cuota ya pagada que salió de un abono y no de efectivo.
    pub abono_usado: i64,
    /// Si se aplazó, la fecha que tenía al principio.
    pub fecha_original: Option<Fecha>,
    /// El interés de esta cuota se suma al capital en vez de ser ganancia.
    pub al_capital: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Abono {
    pub monto: i64,
    pub cuota_inicio: i64,
}

#[derive(Clone, Debug)]
pub struct Plan {
    pub monto: i64,
    pub tasa: f64,
    pub dias: i32,
    pub interes_total: i64,
    pub total: i64,
    pub cuota: i64,
    pub cuotas: Vec<Cuota>,
}

pub fn tasa_automatica(tasa_semana: f64, dias: i32) -> f64 {
    (tasa_semana / 7.0) * f64::from(dias)
}

fn interes_de(monto: i64, tasa: f64) -> i64 {
    redondear((monto as f64 * tasa) / 100.0) as i64
}

fn dividir(a: i64, b: i64) -> i64 {
    redondear(a as f64 / b as f64) as i64
}

/// Reparte un total sin perder un céntimo: (monto, interés, capital).
fn repartir(total: i64, interes: i64, cantidad: i64) -> impl Iterator<Item = (i64, i64, i64)> {
    let base = dividir(total, cantidad);
    (1..=cantidad).map(move |n| {
        let monto = if n == cantidad { total - base * (cantidad - 1) } else { base };
        let i = if total > 0 {
            redondear((interes as f64 * monto as f64) / total as f64) as i64
        } else {
            0
        };
        (monto, i, monto - i)
    })
}

/// Cronograma de un préstamo nuevo.
pub fn generar(monto: i64, tasa: f64, cantidad: i64, frecuencia: Frecuencia, inicio: Fecha) -> Plan {
    let cantidad = cantidad.max(1);
    let interes_total = interes_de(monto, tasa);
    let total = monto + interes_total;
    let cuotas = repartir(total, interes_total, cantidad)
        .zip(1..)
        .map(|((monto, interes, capital), numero)| Cuota {
            numero,
            fecha: inicio.mas((numero as i32 - 1) * frecuencia.dias()),
            monto,
            interes,
            capital,
            pagada: false,
            fecha_pago: None,
            abono_usado: 0,
            fecha_original: None,
            al_capital: false,
        })
        .collect();
    Plan {
        monto,
        tasa,
        dias: frecuencia.dias() * cantidad as i32,
        interes_total,
        total,
        cuota: dividir(total, cantidad),
        cuotas,
    }
}

/// Lo que un abono hace en cada cuota.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Aplicado {
    pub abono: i64,
    pub a_cobrar: i64,
}

/// Reparte los abonos desde su cuota de inicio, de la más antigua a la más
/// nueva. El resultado va en el mismo orden que `cuotas` (por número).
///
/// Diferencia con el JavaScript: allí, una cuota ya pagada no gastaba nada
/// del abono que la cubrió, y ese dinero se descontaba otra vez en la
/// siguiente. Aquí cada cuota pagada recuerda cuánto abono usó.
pub fn repartir_abonos(cuotas: &[Cuota], abonos: &[Abono]) -> Vec<Aplicado> {
    let mut disponible = 0;
    let mut usados = vec![false; abonos.len()];
    cuotas
        .iter()
        .map(|c| {
            for (a, usado) in abonos.iter().zip(&mut usados) {
                if !*usado && a.monto > 0 && a.cuota_inicio.max(1) == c.numero {
                    disponible += a.monto;
                    *usado = true;
                }
            }
            if c.pagada {
                disponible = (disponible - c.abono_usado).max(0);
                return Aplicado::default();
            }
            let abono = c.monto.min(disponible);
            disponible -= abono;
            Aplicado { abono, a_cobrar: c.monto - abono }
        })
        .collect()
}

/// Qué parte de un pago sobre esta cuota es interés: proporcional, y exacta
/// cuando se paga entera.
pub fn interes_en(c: &Cuota, pagado: i64) -> i64 {
    if c.monto > 0 {
        redondear((c.interes as f64 * pagado as f64) / c.monto as f64) as i64
    } else {
        0
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Resumen {
    pub cuotas: i64,
    pub pagadas: i64,
    pub vencidas: i64,
    /// Días de atraso de la cuota sin cobrar más antigua.
    pub atraso: i32,
    pub pagado: i64,
    pub pendiente: i64,
    pub saldo_favor: i64,
    pub total_abonos: i64,
    pub interes_cobrado: i64,
    pub interes_por_cobrar: i64,
    pub capital_recuperado: i64,
    pub capital_pendiente: i64,
    /// Interés cobrado que se sumó al capital.
    pub reinvertido: i64,
}

impl Resumen {
    pub fn terminado(&self) -> bool {
        self.cuotas > 0 && self.pagadas == self.cuotas
    }
}

/// Todo lo que se muestra de un préstamo sale de aquí, para que ninguna
/// pantalla contradiga a otra.
pub fn resumir(
    monto: i64, interes_total: i64, total: i64, cuotas: &[Cuota], abonos: &[Abono], hoy: Fecha,
) -> Resumen {
    let reparto = repartir_abonos(cuotas, abonos);
    let mut r = Resumen { cuotas: cuotas.len() as i64, ..Default::default() };
    let (mut interes_cuotas, mut capital_cuotas, mut aplicado, mut consumido) = (0, 0, 0, 0);
    for (c, a) in cuotas.iter().zip(&reparto) {
        if c.al_capital {
            r.reinvertido += interes_en(c, if c.pagada { c.monto } else { a.abono });
        }
        if c.pagada {
            r.pagadas += 1;
            r.pagado += c.monto;
            interes_cuotas += c.interes;
            capital_cuotas += c.capital;
            consumido += c.abono_usado;
        } else {
            aplicado += a.abono;
            if c.fecha < hoy {
                r.vencidas += 1;
                r.atraso = r.atraso.max(hoy.0 - c.fecha.0);
            }
        }
    }
    r.total_abonos = abonos.iter().map(|a| a.monto).sum();
    r.saldo_favor = (r.total_abonos - aplicado - consumido).max(0);
    let interes_abonos = if total > 0 {
        redondear((interes_total as f64 * aplicado as f64) / total as f64) as i64
    } else {
        0
    };
    r.pendiente = (total - r.pagado - aplicado).max(0);
    r.interes_cobrado = interes_cuotas + interes_abonos;
    r.capital_recuperado = capital_cuotas + aplicado - interes_abonos;
    r.reinvertido = r.reinvertido.min(r.interes_cobrado);
    r.interes_por_cobrar = (interes_total - r.interes_cobrado).max(0);
    r.capital_pendiente = (monto - r.capital_recuperado).max(0);
    r
}

#[derive(Clone, Debug)]
pub struct Recalculo {
    pub plan: Plan,
    pub avisos: Vec<String>,
    pub capital_restante: i64,
    pub interes_pendiente: i64,
}

/// Cambia las condiciones de un préstamo con pagos. Lo cobrado no se toca:
/// las cuotas pagadas quedan igual y solo se rehace lo que falta.
pub fn recalcular(
    monto: i64, tasa: f64, cantidad: i64, frecuencia: Frecuencia, inicio: Fecha, pagadas: &[Cuota],
) -> Result<Recalculo, String> {
    let cantidad = cantidad.max(1);
    let n_pagadas = pagadas.len() as i64;
    let capital_cobrado: i64 = pagadas.iter().map(|c| c.capital).sum();
    let interes_cobrado: i64 = pagadas.iter().map(|c| c.interes).sum();
    let cobrado = capital_cobrado + interes_cobrado;

    let capital_restante = monto - capital_cobrado;
    if capital_restante <= 0 {
        return Err(format!(
            "Ya cobraste {} de capital y el monto nuevo no es mayor: no queda nada por recalcular. Usa Refinanciar.",
            formatear(capital_cobrado)
        ));
    }
    let restantes = cantidad - n_pagadas;
    if restantes < 1 {
        return Err(format!(
            "Ya cobraste {n_pagadas} cuota(s): el plan necesita al menos {} en total.",
            n_pagadas + 1
        ));
    }

    let mut avisos = Vec::new();
    let interes_plan = interes_de(monto, tasa);
    let interes_total = interes_plan.max(interes_cobrado);
    let interes_pendiente = interes_total - interes_cobrado;
    if interes_plan < interes_cobrado {
        avisos.push(format!(
            "Ya cobraste {} de interés y con los datos nuevos tocaban {}. Se respeta lo cobrado: en adelante solo se recupera capital.",
            formatear(interes_cobrado),
            formatear(interes_plan)
        ));
    }

    let pendiente = capital_restante + interes_pendiente;
    let cuota = dividir(pendiente, restantes);
    if cuota < CUOTA_MINIMA {
        return Err("La cuota quedaría menor a S/ 0.10. Reduce el número de cuotas.".into());
    }

    // Las pendientes ocupan los números libres del plan.
    let libres = (1..).filter(|n| !pagadas.iter().any(|c| c.numero == *n));
    let nuevas = libres.zip(repartir(pendiente, interes_pendiente, restantes)).map(
        |(numero, (monto, interes, capital))| Cuota {
            numero,
            fecha: inicio.mas((numero as i32 - 1) * frecuencia.dias()),
            monto,
            interes,
            capital,
            pagada: false,
            fecha_pago: None,
            abono_usado: 0,
            fecha_original: None,
            al_capital: false,
        },
    );
    let mut cuotas: Vec<Cuota> = pagadas.iter().cloned().chain(nuevas).collect();
    let mayor_nueva = cuotas[pagadas.len()..].iter().map(|c| c.numero).max().unwrap_or(0);
    cuotas.sort_by_key(|c| c.numero);

    let total = monto + interes_total;
    if n_pagadas > 0 {
        avisos.push(format!(
            "Las {n_pagadas} cuota(s) cobradas ({}) quedan como están. Faltan {} de {}.",
            formatear(cobrado),
            formatear(total - cobrado),
            formatear(total)
        ));
    }
    if let (Some(p), Some(u)) = (
        cuotas.iter().find(|c| !c.pagada),
        pagadas.iter().max_by_key(|c| c.numero),
    ) {
        if p.fecha <= u.fecha {
            avisos.push(format!(
                "La cuota {} ({}) cae antes o el mismo día que la última cobrada ({}). Revisa la fecha de inicio.",
                p.numero,
                p.fecha.local(),
                u.fecha.local()
            ));
        }
    }
    Ok(Recalculo {
        plan: Plan {
            monto,
            tasa,
            dias: frecuencia.dias() * cantidad.max(mayor_nueva) as i32,
            interes_total,
            total,
            cuota,
            cuotas,
        },
        avisos,
        capital_restante,
        interes_pendiente,
    })
}

/// Revisa lo escrito en el formulario; el primer problema manda.
pub fn validar(monto: i64, tasa: f64, cantidad: i64) -> Result<(), String> {
    if monto < 100 {
        return Err("El monto debe ser de S/ 1.00 o más.".into());
    }
    if cantidad < 1 {
        return Err("El número de cuotas debe ser 1 o más.".into());
    }
    if cantidad > MAX_CUOTAS {
        return Err(format!("Máximo {MAX_CUOTAS} cuotas por préstamo."));
    }
    if !tasa.is_finite() || tasa < 0.0 {
        return Err("El interés no puede ser negativo.".into());
    }
    if tasa > 1000.0 {
        return Err("El interés es demasiado alto (máximo 1000%).".into());
    }
    if monto as f64 * (1.0 + tasa / 100.0) / (cantidad as f64) < CUOTA_MINIMA as f64 {
        return Err("La cuota quedaría menor a S/ 0.10. Reduce el número de cuotas.".into());
    }
    Ok(())
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn plan() -> Plan {
        generar(20_000, 20.0, 4, Frecuencia::Semanal, Fecha::de(2026, 12, 1))
    }

    #[test]
    fn el_abono_no_se_cuenta_dos_veces() {
        let mut p = plan();
        let abonos = [Abono { monto: 6_000, cuota_inicio: 1 }];
        let r = |p: &Plan| resumir(p.monto, p.interes_total, p.total, &p.cuotas, &abonos, Fecha::de(2026, 12, 1));
        assert_eq!(r(&p).pendiente, 18_000);
        p.cuotas[0].pagada = true;
        p.cuotas[0].abono_usado = 6_000;
        assert_eq!(r(&p).pendiente, 18_000);
        assert_eq!(r(&p).capital_recuperado, 5_000);
        assert_eq!(r(&p).saldo_favor, 0);
    }

    #[test]
    fn abono_parcial_y_el_resto_en_efectivo() {
        let mut p = plan();
        let abonos = [Abono { monto: 4_000, cuota_inicio: 1 }];
        p.cuotas[0].pagada = true;
        p.cuotas[0].abono_usado = 4_000;
        let r = resumir(p.monto, p.interes_total, p.total, &p.cuotas, &abonos, Fecha(0));
        assert_eq!(r.pendiente, 18_000);
    }

    #[test]
    fn las_cuotas_suman_el_total() {
        for monto in (100..90_000).step_by(377) {
            for n in [1, 3, 7, 24, 100] {
                let p = generar(monto, 7.142857, n, Frecuencia::Diaria, Fecha(0));
                assert_eq!(p.cuotas.iter().map(|c| c.monto).sum::<i64>(), p.total);
            }
        }
    }
}
