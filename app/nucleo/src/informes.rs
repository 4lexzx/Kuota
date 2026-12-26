//! Resúmenes que se muestran: panel, calendario, capital, mensajes y CSV.

use crate::base::{Base, Estado, MovCapital, Prestamo, Res, RetiroGanancia};
use crate::calculo::{interes_en, repartir_abonos};
use crate::dinero::{formatear, porcentaje, sin_simbolo};
use crate::fecha::{dias_del_mes, Fecha};
use std::fmt::Write;

/// Una cuota por cobrar, con lo que falta de verdad (abonos descontados).
#[derive(Clone, Debug)]
pub struct PorCobrar {
    pub prestamo: i64,
    pub cliente_id: i64,
    pub numero: i64,
    pub de: i64,
    pub fecha: Fecha,
    pub monto: i64,
    /// Parte de `monto` que es interés.
    pub interes: i64,
    /// Lo que ya dio de esta cuota.
    pub dado: i64,
    pub aplazada: bool,
    pub libre: bool,
    pub cliente: String,
    pub telefono: String,
}

#[derive(Clone, Debug, Default)]
pub struct Panel {
    pub vencidas: Vec<PorCobrar>,
    pub hoy: Vec<PorCobrar>,
    pub semana: Vec<PorCobrar>,
    pub cobrado_hoy: i64,
    pub por_cobrar: i64,
    pub capital_en_calle: i64,
    pub interes_por_cobrar: i64,
    pub interes_ganado: i64,
    pub reinvertido: i64,
    pub capital_recuperado: i64,
    pub activos: usize,
    /// Lo que entra hoy y cada uno de los 6 días siguientes.
    pub dias: [i64; 8],
}

pub fn suma(lista: &[PorCobrar]) -> i64 {
    lista.iter().map(|c| c.monto).sum()
}

pub fn pendientes(p: &Prestamo) -> Vec<PorCobrar> {
    if p.estado != Estado::Activo {
        return vec![];
    }
    p.cuotas
        .iter()
        .zip(repartir_abonos(&p.cuotas, &p.abonos_simples()))
        .filter(|(c, a)| !c.pagada && a.a_cobrar > 0)
        .map(|(c, a)| PorCobrar {
            prestamo: p.id,
            cliente_id: p.cliente_id,
            numero: c.numero,
            de: p.resumen.cuotas,
            fecha: c.fecha,
            monto: a.a_cobrar,
            interes: c.interes - interes_en(c, a.abono),
            dado: a.abono,
            aplazada: c.fecha_original.is_some(),
            libre: p.libre,
            cliente: p.cliente.clone(),
            telefono: p.telefono.clone(),
        })
        .collect()
}

/// Dinero que entró en una fecha: cuotas en efectivo más abonos.
pub fn cobrado_entre(prestamos: &[Prestamo], desde: Fecha, hasta: Fecha) -> i64 {
    let en = |f: Fecha| f >= desde && f <= hasta;
    prestamos
        .iter()
        .map(|p| {
            let cuotas: i64 = p
                .cuotas
                .iter()
                .filter(|c| c.pagada && c.fecha_pago.is_some_and(en))
                .map(|c| c.monto - c.abono_usado)
                .sum();
            cuotas + p.abonos.iter().filter(|a| en(a.fecha)).map(|a| a.monto).sum::<i64>()
        })
        .sum()
}

pub fn panel(prestamos: &[Prestamo], hoy: Fecha) -> Panel {
    let mut r = Panel { cobrado_hoy: cobrado_entre(prestamos, hoy, hoy), ..Default::default() };
    for p in prestamos {
        // El interés de los refinanciados también se ganó.
        r.interes_ganado += p.resumen.interes_cobrado;
        r.reinvertido += p.resumen.reinvertido;
        r.capital_recuperado += p.resumen.capital_recuperado;
        if p.estado != Estado::Activo {
            continue;
        }
        r.activos += 1;
        r.por_cobrar += p.resumen.pendiente;
        r.capital_en_calle += p.resumen.capital_pendiente;
        r.interes_por_cobrar += p.resumen.interes_por_cobrar;
        for c in pendientes(p) {
            let d = c.fecha.0 - hoy.0;
            if (0..8).contains(&d) {
                r.dias[d as usize] += c.monto;
            }
            match d {
                i32::MIN..=-1 => r.vencidas.push(c),
                0 => r.hoy.push(c),
                1..=7 => r.semana.push(c),
                _ => {}
            }
        }
    }
    for l in [&mut r.vencidas, &mut r.hoy, &mut r.semana] {
        l.sort_by(|a, b| (a.fecha, &a.cliente, a.numero).cmp(&(b.fecha, &b.cliente, b.numero)));
    }
    r
}

/// Un número por día del mes: lo que falta cobrar ese día.
pub fn calendario(prestamos: &[Prestamo], anio: i32, mes: u32) -> Vec<i64> {
    let primero = Fecha::de(anio, mes, 1);
    let mut dias = vec![0; dias_del_mes(anio, mes) as usize];
    for c in prestamos.iter().flat_map(pendientes) {
        if let Some(d) = usize::try_from(c.fecha.0 - primero.0).ok().and_then(|i| dias.get_mut(i)) {
            *d += c.monto;
        }
    }
    dias
}

/// Cuánto tienes y dónde está.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Dinero {
    /// Capital tuyo: lo que pusiste, menos lo que sacaste, más lo reinvertido.
    pub capital: i64,
    pub prestado: i64,
    /// Capital sin prestar.
    pub disponible: i64,
    /// Lo que prestaste por encima del capital anotado.
    pub sin_anotar: i64,
    /// Interés cobrado que no pasó al capital ni sacaste.
    pub ganancia: i64,
}

impl Dinero {
    pub fn total(&self) -> i64 {
        self.disponible + self.prestado + self.ganancia.max(0)
    }
}

pub fn dinero(movs: &[MovCapital], retiros: &[RetiroGanancia], panel: &Panel) -> Dinero {
    let capital = movs.iter().map(|m| m.monto).sum::<i64>() + panel.reinvertido;
    let prestado = panel.capital_en_calle;
    let pasada: i64 = movs.iter().filter(|m| m.tipo == "ganancia").map(|m| m.monto).sum();
    Dinero {
        capital,
        prestado,
        disponible: (capital - prestado).max(0),
        sin_anotar: (prestado - capital).max(0),
        ganancia: panel.interes_ganado - panel.reinvertido - pasada - retiros.iter().map(|r| r.monto).sum::<i64>(),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PorReponer {
    pub id: i64,
    pub falta: i64,
    pub fecha: Fecha,
    pub nota: String,
}

/// Retiros de capital que prometiste devolver, el más próximo primero.
pub fn por_reponer(movs: &[MovCapital]) -> Vec<PorReponer> {
    let mut lista: Vec<PorReponer> = movs
        .iter()
        .filter_map(|m| {
            let vuelto: i64 = movs.iter().filter(|r| r.retiro == Some(m.id)).map(|r| r.monto).sum();
            Some(PorReponer { id: m.id, falta: -m.monto - vuelto, fecha: m.reponer_el?, nota: m.nota.clone() })
        })
        .filter(|r| r.falta > 0)
        .collect();
    lista.sort_by_key(|r| (r.fecha, r.id));
    lista
}

/// Dinero que entró una vez, y qué parte fue interés.
#[derive(Clone, Debug, PartialEq)]
pub struct Entrada {
    pub fecha: Fecha,
    pub prestamo: i64,
    pub cliente: String,
    pub monto: i64,
    pub interes: i64,
}

/// Todo lo cobrado, un renglón por pago. El interés de los renglones de un
/// préstamo suma exactamente su `interes_cobrado`: ninguna pantalla contradice
/// a otra.
pub fn entradas(prestamos: &[Prestamo]) -> Vec<Entrada> {
    let mut todas = vec![];
    for p in prestamos {
        let nueva = |fecha, monto, interes| Entrada { fecha, prestamo: p.id, cliente: p.cliente.clone(), monto, interes };
        let mut suyas: Vec<Entrada> = p
            .cuotas
            .iter()
            .filter(|c| c.pagada && c.monto > c.abono_usado)
            .map(|c| nueva(c.fecha_pago.unwrap_or(c.fecha), c.monto - c.abono_usado, c.interes - interes_en(c, c.abono_usado)))
            .collect();
        suyas.extend(p.abonos.iter().map(|a| {
            let interes = if p.total > 0 { (p.interes_total as f64 * a.monto as f64 / p.total as f64).round() as i64 } else { 0 };
            nueva(a.fecha, a.monto, interes)
        }));
        suyas.sort_by_key(|e| e.fecha);
        // Los redondeos se ajustan en los últimos pagos.
        let mut falta = p.resumen.interes_cobrado - suyas.iter().map(|e| e.interes).sum::<i64>();
        for e in suyas.iter_mut().rev() {
            let antes = e.interes;
            e.interes = (e.interes + falta).clamp(0, e.monto);
            falta -= e.interes - antes;
        }
        todas.extend(suyas);
    }
    todas.sort_by_key(|e| e.fecha);
    todas
}

/// (interés, total cobrado) entre dos fechas, incluidas.
pub fn ganado(entradas: &[Entrada], desde: Fecha, hasta: Fecha) -> (i64, i64) {
    entradas.iter().filter(|e| e.fecha >= desde && e.fecha <= hasta).fold((0, 0), |(i, m), e| (i + e.interes, m + e.monto))
}

/// Tramos para la gráfica: por día hasta 31 días, por mes si es más.
pub fn tramos(desde: Fecha, hasta: Fecha) -> Vec<(Fecha, Fecha)> {
    let mut r = vec![];
    let mut d = desde;
    let por_dia = hasta.0 - desde.0 < 31;
    while d <= hasta {
        let fin = if por_dia {
            d
        } else {
            let (a, m, _) = d.partes();
            Fecha::de(a, m, dias_del_mes(a, m)).min(hasta)
        };
        r.push((d, fin));
        d = fin.mas(1);
    }
    r
}

/// Porcentaje de cuotas pagadas a tiempo, o `None` si aún no venció ninguna.
pub fn puntualidad<'a>(prestamos: impl Iterator<Item = &'a Prestamo>, hoy: Fecha) -> Option<i64> {
    let (mut a_tiempo, mut total) = (0, 0);
    for c in prestamos.filter(|p| p.estado != Estado::Refinanciado && !p.libre).flat_map(|p| &p.cuotas) {
        if c.pagada {
            total += 1;
            a_tiempo += i64::from(c.fecha_pago.is_none_or(|f| f <= c.fecha));
        } else if c.fecha < hoy {
            total += 1;
        }
    }
    (total > 0).then(|| a_tiempo * 100 / total)
}

// ------------------------------------------------------------- mensajes

fn saludo(cliente: &str, negocio: &str) -> String {
    if negocio.is_empty() {
        format!("Hola {cliente}.")
    } else {
        format!("Hola {cliente}, te escribo de {negocio}.")
    }
}

/// Un mensaje de cobro: todo lo que un cliente debe en el mismo grupo de cobros.
#[derive(Clone, Debug)]
pub struct Recado {
    pub primero: PorCobrar,
    pub cuotas: usize,
    pub monto: i64,
}

/// Junta los cobros por cliente, para no escribirle dos veces a la misma persona.
pub fn recados(cobros: &[PorCobrar]) -> Vec<Recado> {
    let mut lista: Vec<Recado> = vec![];
    for c in cobros {
        match lista.iter_mut().find(|r| r.primero.cliente_id == c.cliente_id) {
            Some(r) => {
                r.cuotas += 1;
                r.monto += c.monto;
                if c.fecha < r.primero.fecha {
                    r.primero = c.clone();
                }
            }
            None => lista.push(Recado { primero: c.clone(), cuotas: 1, monto: c.monto }),
        }
    }
    lista
}

/// El mensaje que trae la app. Entre llaves va lo que cambia con cada cliente.
pub fn mensaje_base(negocio: &str) -> String {
    format!("{}\n\nTe recuerdo tu pago de {{monto}} ({{cuota}}), que {{cuando}}.\n\n¡Gracias!", saludo("{nombre}", negocio))
}

pub fn redactar(plantilla: &str, r: &Recado, hoy: Fecha) -> String {
    let c = &r.primero;
    let cuota = match (r.cuotas, c.de) {
        (2.., _) => format!("{} cuotas", r.cuotas),
        (_, 1) => "pago único".into(),
        _ => format!("cuota {} de {}", c.numero, c.de),
    };
    let cuando = match c.fecha.0 - hoy.0 {
        0 => "vence hoy".to_owned(),
        1 => "vence mañana".to_owned(),
        n if n < 0 => format!("venció el {}", c.fecha.local()),
        _ => format!("vence el {}", c.fecha.local()),
    };
    // El nombre va al final: lo que escribió la persona no se toma como llave.
    plantilla
        .replace("{monto}", &formatear(r.monto))
        .replace("{cuota}", &cuota)
        .replace("{cuando}", &cuando)
        .replace("{nombre}", &c.cliente)
}

/// Cada pago con lo que quedó debiendo después, del más antiguo al más nuevo.
pub fn pagos_con_saldo(p: &Prestamo) -> Vec<(&crate::base::AbonoReg, i64)> {
    let mut lista: Vec<_> = p.abonos.iter().collect();
    lista.sort_by_key(|a| (a.fecha, a.id));
    let mut debe = p.total;
    lista
        .into_iter()
        .map(|a| {
            debe -= a.monto;
            (a, debe)
        })
        .collect()
}

/// Estado de cuenta para enviar al cliente.
pub fn estado_de_cuenta(p: &Prestamo, negocio: &str) -> String {
    let r = &p.resumen;
    if p.libre {
        let mut t = format!("{}\n\nTe presté {} y te falta {}.", saludo(&p.cliente, negocio), formatear(p.total), formatear(r.pendiente));
        if !p.abonos.is_empty() {
            t.push_str("\n\nTus pagos:");
        }
        for (a, quedo) in pagos_con_saldo(p) {
            let _ = write!(t, "\n{}: {} (quedó en {})", a.fecha.local(), formatear(a.monto), formatear(quedo));
        }
        return t;
    }
    let mut t = format!(
        "{}\n\nEstado de tu préstamo del {}:\nPrestado: {}\nTotal a pagar: {}\nPagado: {}\nTe falta: {}\nCuotas pagadas: {} de {}",
        saludo(&p.cliente, negocio), p.inicio.local(), formatear(p.monto), formatear(p.total),
        formatear(p.total - r.pendiente), formatear(r.pendiente), r.pagadas, r.cuotas
    );
    if r.vencidas > 0 {
        let _ = write!(t, "\nCuotas atrasadas: {}", r.vencidas);
    }
    if let Some(c) = pendientes(p).first() {
        let _ = write!(t, "\nPróximo pago: {} el {}", formatear(c.monto), c.fecha.local());
    }
    t
}

/// Enlace de WhatsApp; `None` si el teléfono no sirve. 9 dígitos = Perú.
pub fn enlace_whatsapp(telefono: &str, mensaje: &str) -> Option<String> {
    let n: String = telefono.chars().filter(char::is_ascii_digit).collect();
    let n = match n.len() {
        9 => format!("51{n}"),
        10..=15 => n,
        _ => return None,
    };
    let mut url = format!("https://wa.me/{n}?text=");
    for b in mensaje.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            url.push(b as char);
        } else {
            let _ = write!(url, "%{b:02X}");
        }
    }
    Some(url)
}

/// Hasta cinco nombres con lo que debe cada uno.
fn quienes(lista: &[&PorCobrar], hoy: Fecha) -> Vec<String> {
    let mut lineas: Vec<String> = lista
        .iter()
        .take(5)
        .map(|c| {
            let tarde = match hoy.0 - c.fecha.0 {
                n if n <= 0 => String::new(),
                1 => " (1 día tarde)".into(),
                n => format!(" ({n} días tarde)"),
            };
            format!("{}: {}{tarde}", c.cliente, formatear(c.monto))
        })
        .collect();
    if lista.len() > 5 {
        lineas.push(format!("y {} más", lista.len() - 5));
    }
    lineas
}

/// Título y texto del recordatorio; `None` si no hay nada que avisar.
/// `repaso`: los de media mañana, tarde y noche, solo si algo sigue sin cobrar.
pub fn aviso(p: &Panel, reponer: &[PorReponer], hoy: Fecha, repaso: bool) -> Option<(String, String)> {
    let ya: Vec<&PorCobrar> = p.hoy.iter().chain(&p.vencidas).collect();
    let total = formatear(suma(&p.hoy) + suma(&p.vencidas));
    if repaso {
        return (!ya.is_empty()).then(|| (format!("Te falta cobrar {total}"), quienes(&ya, hoy).join("\n")));
    }
    let toca: Vec<_> = reponer.iter().filter(|r| r.fecha <= hoy).collect();
    let manana: Vec<&PorCobrar> = p.semana.iter().filter(|c| c.fecha == hoy.mas(1)).collect();
    let mut lineas = quienes(&ya, hoy);
    let titulo = if !p.hoy.is_empty() {
        format!("Buenos días. Hoy cobras {total}")
    } else if !ya.is_empty() {
        format!("Buenos días. Tienes {total} atrasado")
    } else if !manana.is_empty() {
        lineas = quienes(&manana, hoy);
        format!("Mañana cobras {}", formatear(manana.iter().map(|c| c.monto).sum()))
    } else if !toca.is_empty() {
        "Te toca reponer capital".into()
    } else {
        return None;
    };
    if !toca.is_empty() {
        lineas.push(format!("Reponer a tu capital: {}", formatear(toca.iter().map(|r| r.falta).sum())));
    }
    Some((titulo, lineas.join("\n")))
}

// ------------------------------------------------------------------ CSV

/// Todo en una hoja. Separado por ";" para que Excel en español lo abra bien.
pub fn csv(base: &Base, hoy: Fecha) -> Res<String> {
    let mut s = String::from("\u{feff}");
    let mut fila = |celdas: &[&str]| {
        for (i, c) in celdas.iter().enumerate() {
            if i > 0 {
                s.push(';');
            }
            // Un texto que empieza así, Excel lo ejecutaría como fórmula.
            let formula = c.starts_with(['=', '+', '@']) || (c.starts_with('-') && c.parse::<f64>().is_err());
            let c = if formula { format!("'{c}") } else { (*c).to_owned() };
            if c.contains([';', '"', '\n']) {
                let _ = write!(s, "\"{}\"", c.replace('"', "\"\""));
            } else {
                s.push_str(&c);
            }
        }
        s.push_str("\r\n");
    };
    let num = |c: i64| sin_simbolo(c).replace(',', "");
    fila(&["CLIENTES"]);
    fila(&["Nombre", "Teléfono", "DNI", "Ubicación", "Notas"]);
    for c in base.clientes()? {
        fila(&[&c.nombre, &c.telefono, &c.dni, &c.ubicacion, &c.notas]);
    }
    let prestamos = base.prestamos(hoy)?;
    fila(&[]);
    fila(&["PRÉSTAMOS"]);
    fila(&["N.º", "Cliente", "Monto", "Interés", "Frecuencia", "Cuotas", "Inicio", "Total", "Estado", "Pagadas", "Capital pendiente", "Interés cobrado", "Por cobrar"]);
    for p in &prestamos {
        let r = &p.resumen;
        let estado = match p.estado {
            Estado::Activo => "Activo",
            Estado::Terminado => "Pagado",
            Estado::Refinanciado => "Refinanciado",
        };
        fila(&[&p.id.to_string(), &p.cliente, &num(p.monto), &porcentaje(p.tasa), p.frecuencia.nombre(),
            &r.cuotas.to_string(), &p.inicio.local(), &num(p.total), estado, &r.pagadas.to_string(),
            &num(r.capital_pendiente), &num(r.interes_cobrado), &num(r.pendiente)]);
    }
    fila(&[]);
    fila(&["CUOTAS"]);
    fila(&["Préstamo", "Cliente", "Cuota", "Fecha", "Monto", "Interés", "Capital", "Estado", "Pagada el"]);
    for p in &prestamos {
        for c in &p.cuotas {
            fila(&[&p.id.to_string(), &p.cliente, &c.numero.to_string(), &c.fecha.local(), &num(c.monto),
                &num(c.interes), &num(c.capital), if c.pagada { "Pagada" } else { "Pendiente" },
                &c.fecha_pago.map_or(String::new(), Fecha::local)]);
        }
    }
    fila(&[]);
    fila(&["ABONOS"]);
    fila(&["Préstamo", "Cliente", "Monto", "Fecha", "Nota"]);
    for p in &prestamos {
        for a in &p.abonos {
            fila(&[&p.id.to_string(), &p.cliente, &num(a.monto), &a.fecha.local(), &a.nota]);
        }
    }
    fila(&[]);
    fila(&["CAPITAL"]);
    fila(&["Tipo", "Monto", "Fecha", "Nota"]);
    for m in base.movimientos()? {
        fila(&[&m.tipo, &num(m.monto), &m.fecha.local(), &m.nota]);
    }
    for r in base.retiros_de_ganancia()? {
        fila(&["retiro de ganancia", &num(-r.monto), &r.fecha.local(), &r.nota]);
    }
    Ok(s)
}
