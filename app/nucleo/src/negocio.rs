//! Lo que se puede hacer: clientes, préstamos, cobros, abonos y capital.

use crate::base::{texto_error, Base, Cliente, Estado, Prestamo, Res};
use crate::calculo::{self, repartir_abonos, Cuota, Frecuencia, Plan};
use crate::dinero::{a_soles, formatear};
use crate::fecha::{ahora, Fecha};
use crate::informes::{self, Dinero};
use rusqlite::{params, Connection};

#[derive(Clone, Debug)]
pub struct Condiciones {
    pub monto: i64,
    pub cuotas: i64,
    pub frecuencia: Frecuencia,
    pub inicio: Fecha,
    /// `None`: la calcula la app según los días.
    pub tasa: Option<f64>,
    pub notas: String,
    /// Pagos libres: una sola deuda que se descuenta con cada pago. `inicio`
    /// es la fecha límite, o `Fecha::SIN_LIMITE`.
    pub libre: bool,
}

#[derive(Clone, Debug)]
pub struct Vista {
    pub plan: Plan,
    pub avisos: Vec<String>,
}

#[derive(Debug, PartialEq)]
pub struct Cobro {
    /// Efectivo que entró (la cuota menos lo que ya cubría un abono).
    pub efectivo: i64,
    pub terminado: bool,
}

impl Base {
    /// Ejecuta todo o nada.
    fn atomico<T>(&self, f: impl FnOnce(&Connection) -> Res<T>) -> Res<T> {
        let tx = self.con.unchecked_transaction().map_err(texto_error)?;
        let r = f(&tx)?;
        tx.commit().map_err(texto_error)?;
        Ok(r)
    }

    // ---------------------------------------------------------- clientes

    /// Crea (id 0) o actualiza un cliente. Devuelve su id.
    pub fn guardar_cliente(&self, c: &Cliente) -> Res<i64> {
        let (nombre, telefono, dni) = (c.nombre.trim(), c.telefono.trim(), c.dni.trim());
        let letras = nombre.chars().count();
        if letras < 2 {
            return Err("Escribe el nombre del cliente.".into());
        }
        if letras > 120 {
            return Err("El nombre es demasiado largo (máximo 120 letras).".into());
        }
        if !dni.is_empty() && !((8..=12).contains(&dni.len()) && dni.bytes().all(|b| b.is_ascii_digit())) {
            return Err("El DNI debe tener entre 8 y 12 dígitos.".into());
        }
        let repetido = self.clientes()?.iter().any(|o| {
            o.id != c.id
                && o.nombre.trim().to_lowercase() == nombre.to_lowercase()
                && o.telefono.trim() == telefono
        });
        if repetido {
            return Err("Ya existe un cliente con ese nombre y teléfono.".into());
        }
        let (ubicacion, notas) = (c.ubicacion.trim(), c.notas.trim());
        if c.id == 0 {
            self.con
                .execute(
                    "INSERT INTO clientes (nombre, telefono, dni, ubicacion, notas, creado_en) VALUES (?,?,?,?,?,?)",
                    params![nombre, telefono, dni, ubicacion, notas, ahora()],
                )
                .map_err(texto_error)?;
            Ok(self.con.last_insert_rowid())
        } else {
            let n = self
                .con
                .execute(
                    "UPDATE clientes SET nombre=?, telefono=?, dni=?, ubicacion=?, notas=? WHERE id=?",
                    params![nombre, telefono, dni, ubicacion, notas, c.id],
                )
                .map_err(texto_error)?;
            if n == 0 { Err("Ese cliente ya no existe.".into()) } else { Ok(c.id) }
        }
    }

    pub fn borrar_cliente(&self, id: i64) -> Res<()> {
        let n: i64 = self
            .con
            .query_row("SELECT COUNT(*) FROM prestamos WHERE cliente_id = ?", [id], |f| f.get(0))
            .map_err(texto_error)?;
        if n > 0 {
            return Err(format!("No se puede borrar: tiene {n} préstamo(s) registrado(s)."));
        }
        self.con.execute("DELETE FROM clientes WHERE id = ?", [id]).map_err(texto_error)?;
        Ok(())
    }

    // --------------------------------------------------------- préstamos

    fn tasa_de(&self, c: &Condiciones) -> f64 {
        if c.libre {
            return c.tasa.unwrap_or(0.0);
        }
        c.tasa.unwrap_or_else(|| {
            calculo::tasa_automatica(self.tasa_semana(), c.frecuencia.dias() * c.cuotas as i32)
        })
    }

    /// Cómo quedaría un préstamo, sin guardar nada. Con `id`, al editarlo.
    pub fn simular(&self, id: Option<i64>, c: &Condiciones) -> Res<Vista> {
        if c.libre && c.cuotas != 1 {
            return self.simular(id, &Condiciones { cuotas: 1, ..c.clone() });
        }
        calculo::validar(c.monto, 0.0, c.cuotas)?;
        let tasa = self.tasa_de(c);
        calculo::validar(c.monto, tasa, c.cuotas)?;
        let mut avisos = vec![];
        let mut pagado = 0;
        let pagadas: Vec<Cuota> = match id {
            Some(id) => {
                let p = self.prestamo(id, c.inicio)?;
                if p.estado == Estado::Refinanciado {
                    return Err("Este préstamo ya se refinanció: no se puede cambiar.".into());
                }
                if p.cuotas.iter().any(|q| !q.pagada && q.fecha_original.is_some()) {
                    avisos.push("Al guardar, las cuotas aplazadas vuelven a su fecha normal y se quitan sus recargos.".to_owned());
                }
                pagado = p.total - p.resumen.pendiente;
                p.cuotas.into_iter().filter(|q| q.pagada).collect()
            }
            None => vec![],
        };
        if pagadas.is_empty() {
            let plan = calculo::generar(c.monto, tasa, c.cuotas, c.frecuencia, c.inicio);
            if plan.total < pagado {
                return Err(format!("Ya te pagó {}: el total no puede ser menor.", formatear(pagado)));
            }
            return Ok(Vista { plan, avisos });
        }
        let r = calculo::recalcular(c.monto, tasa, c.cuotas, c.frecuencia, c.inicio, &pagadas)?;
        avisos.extend(r.avisos);
        Ok(Vista { plan: r.plan, avisos })
    }

    pub fn crear_prestamo(&self, cliente: i64, c: &Condiciones) -> Res<i64> {
        let plan = self.simular(None, c)?.plan;
        self.atomico(|tx| insertar_prestamo(tx, cliente, c, &plan, None))
    }

    pub fn editar_prestamo(&self, id: i64, c: &Condiciones) -> Res<Vec<String>> {
        let v = self.simular(Some(id), c)?;
        let p = &v.plan;
        self.atomico(|tx| {
            tx.execute(
                "UPDATE prestamos SET monto=?, tasa_pct=?, tasa_origen=?, frecuencia=?, num_cuotas=?,
                   fecha_inicio=?, dias_totales=?, interes_total=?, total_pagar=?, cuota=?, notas=? WHERE id=?",
                params![
                    a_soles(p.monto), p.tasa, origen(c), c.frecuencia.clave(), p.cuotas.len() as i64,
                    c.inicio.iso(), p.dias, a_soles(p.interes_total), a_soles(p.total),
                    a_soles(p.cuota), c.notas.trim(), id
                ],
            )
            .map_err(texto_error)?;
            tx.execute("DELETE FROM cuotas WHERE prestamo_id = ? AND estado <> 'pagada'", [id])
                .map_err(texto_error)?;
            insertar_cuotas(tx, id, p.cuotas.iter().filter(|q| !q.pagada))?;
            // El plan pudo acortarse: un abono no puede empezar en una cuota que no existe.
            tx.execute(
                "UPDATE abonos SET cuota_inicio = MIN(cuota_inicio,
                   (SELECT MAX(numero) FROM cuotas WHERE prestamo_id = ?1)) WHERE prestamo_id = ?1",
                [id],
            )
            .map_err(texto_error)?;
            Ok(())
        })?;
        self.cubrir_con_abonos(id)?;
        Ok(v.avisos)
    }

    pub fn borrar_prestamo(&self, id: i64) -> Res<()> {
        let p = self.prestamo(id, Fecha::hoy())?;
        if p.resumen.pagadas > 0 || !p.abonos.is_empty() {
            return Err("Este préstamo ya tiene cobros. Deshazlos primero si de verdad quieres borrarlo.".into());
        }
        self.con.execute("DELETE FROM prestamos WHERE id = ?", [id]).map_err(texto_error)?;
        Ok(())
    }

    // ------------------------------------------------------------ cobros

    fn abierto(&self, id: i64) -> Res<Prestamo> {
        let p = self.prestamo(id, Fecha::hoy())?;
        if p.estado == Estado::Refinanciado {
            return Err("Este préstamo se refinanció: cobra en el nuevo.".into());
        }
        Ok(p)
    }

    /// Cobra la cuota entera. Con `al_capital`, su interés se suma al capital.
    pub fn cobrar(&self, id: i64, numero: i64, fecha: Fecha, al_capital: bool) -> Res<Cobro> {
        let p = self.abierto(id)?;
        let i = p.cuotas.iter().position(|c| c.numero == numero).ok_or("Esa cuota no existe.")?;
        if p.cuotas[i].pagada {
            return Err("Esa cuota ya está cobrada.".into());
        }
        let a = repartir_abonos(&p.cuotas, &p.abonos_simples())[i];
        self.atomico(|tx| {
            marcar(tx, id, numero, fecha, a.abono)?;
            destinar_interes(tx, id, numero, al_capital)
        })?;
        Ok(Cobro { efectivo: a.a_cobrar, terminado: self.sincronizar(id)? })
    }

    /// Pagó solo una parte: queda pendiente el resto, con otra fecha.
    /// Devuelve lo que falta de esa cuota.
    pub fn cobrar_parte(
        &self, id: i64, numero: i64, monto: i64, fecha: Fecha, resto_el: Fecha, al_capital: bool,
    ) -> Res<i64> {
        if monto <= 0 {
            return Err("Escribe cuánto te pagó.".into());
        }
        let p = self.abierto(id)?;
        let i = p.cuotas.iter().position(|c| c.numero == numero).ok_or("Esa cuota no existe.")?;
        let c = &p.cuotas[i];
        if c.pagada {
            return Err("Esa cuota ya está cobrada.".into());
        }
        let falta = repartir_abonos(&p.cuotas, &p.abonos_simples())[i].a_cobrar;
        if monto >= falta {
            return Err(format!("Eso cubre toda la cuota ({}). Elige \"Todo\".", formatear(falta)));
        }
        if resto_el < fecha {
            return Err("La fecha del resto no puede ser anterior al pago.".into());
        }
        self.atomico(|tx| {
            tx.execute(
                "INSERT INTO abonos (prestamo_id, monto, fecha, cuota_inicio, nota, creado_en) VALUES (?,?,?,?,?,?)",
                params![id, a_soles(monto), fecha.iso(), numero, format!("Parte de la cuota {numero}"), ahora()],
            )
            .map_err(texto_error)?;
            mover_cuota(tx, id, c, resto_el)?;
            destinar_interes(tx, id, numero, al_capital)
        })?;
        Ok(falta - monto)
    }

    /// Cambia la fecha de una cuota y, si se pide, corre las siguientes los
    /// mismos días. El recargo es interés extra que se suma a esa cuota.
    pub fn aplazar(&self, id: i64, numero: i64, nueva: Fecha, siguientes: bool, recargo: i64) -> Res<()> {
        if recargo < 0 {
            return Err("El recargo no puede ser negativo.".into());
        }
        let p = self.abierto(id)?;
        let c = p.cuotas.iter().find(|c| c.numero == numero).ok_or("Esa cuota no existe.")?;
        if c.pagada {
            return Err("Esa cuota ya está cobrada.".into());
        }
        let dias = nueva.0 - c.fecha.0;
        if dias == 0 && recargo == 0 {
            return Err(format!("Ya vence el {}. Elige otra fecha.", c.fecha.local()));
        }
        self.atomico(|tx| {
            mover_cuota(tx, id, c, nueva)?;
            if siguientes && dias != 0 {
                for otra in p.cuotas.iter().filter(|o| o.numero > numero && !o.pagada) {
                    mover_cuota(tx, id, otra, otra.fecha.mas(dias))?;
                }
            }
            if recargo > 0 {
                let r = a_soles(recargo);
                tx.execute(
                    "UPDATE cuotas SET monto = ROUND(monto + ?1, 2), interes = ROUND(interes + ?1, 2)
                     WHERE prestamo_id = ?2 AND numero = ?3",
                    params![r, id, numero],
                )
                .map_err(texto_error)?;
                tx.execute(
                    "UPDATE prestamos SET interes_total = ROUND(interes_total + ?1, 2),
                       total_pagar = ROUND(total_pagar + ?1, 2) WHERE id = ?2",
                    params![r, id],
                )
                .map_err(texto_error)?;
            }
            Ok(())
        })
    }

    pub fn deshacer_cobro(&self, id: i64, numero: i64) -> Res<()> {
        let p = self.abierto(id)?;
        let c = p.cuotas.iter().find(|c| c.numero == numero).ok_or("Esa cuota no existe.")?;
        if !c.pagada {
            return Err("Esa cuota ya estaba pendiente.".into());
        }
        if c.abono_usado >= c.monto {
            return Err("Esta cuota la cubrió un abono. Borra el abono para dejarla pendiente.".into());
        }
        self.con
            .execute(
                "UPDATE cuotas SET estado='pendiente', fecha_pago=NULL, abono_usado=0,
                   interes_a_capital=0 WHERE prestamo_id=? AND numero=?",
                params![id, numero],
            )
            .map_err(texto_error)?;
        self.sincronizar(id)?;
        Ok(())
    }

    /// Registra dinero a cuenta. Devuelve cuántas cuotas quedaron cubiertas.
    pub fn abonar(&self, id: i64, monto: i64, fecha: Fecha, nota: &str) -> Res<usize> {
        if monto <= 0 {
            return Err("Escribe cuánto te entregó.".into());
        }
        let p = self.abierto(id)?;
        let falta = p.resumen.pendiente;
        if falta == 0 {
            return Err("Este préstamo ya está pagado.".into());
        }
        if monto > falta {
            return Err(format!("Es más de lo que debe. Le falta pagar {}.", formatear(falta)));
        }
        let inicio = p.cuotas.iter().find(|c| !c.pagada).map_or(1, |c| c.numero);
        self.con
            .execute(
                "INSERT INTO abonos (prestamo_id, monto, fecha, cuota_inicio, nota, creado_en) VALUES (?,?,?,?,?,?)",
                params![id, a_soles(monto), fecha.iso(), inicio, nota.trim(), ahora()],
            )
            .map_err(texto_error)?;
        self.cubrir_con_abonos(id)
    }

    pub fn borrar_abono(&self, id: i64, abono: i64) -> Res<()> {
        let p = self.abierto(id)?;
        let quedan: i64 = p.abonos.iter().filter(|a| a.id != abono).map(|a| a.monto).sum();
        // Cuotas pagadas mitad abono, mitad efectivo: el efectivo ya entró.
        let mixto: i64 = p
            .cuotas
            .iter()
            .filter(|c| c.pagada && c.abono_usado < c.monto)
            .map(|c| c.abono_usado)
            .sum();
        if mixto > quedan {
            return Err("Una cuota cobrada ya usó parte de este abono. Deshaz ese cobro primero.".into());
        }
        self.atomico(|tx| {
            tx.execute("DELETE FROM abonos WHERE id = ? AND prestamo_id = ?", [abono, id])
                .map_err(texto_error)?;
            tx.execute(
                "UPDATE cuotas SET estado='pendiente', fecha_pago=NULL, abono_usado=0
                 WHERE prestamo_id=? AND estado='pagada' AND abono_usado >= monto - 0.001 AND abono_usado > 0",
                [id],
            )
            .map_err(texto_error)?;
            Ok(())
        })?;
        self.cubrir_con_abonos(id)?;
        self.sincronizar(id)?;
        Ok(())
    }

    /// Da por pagadas las cuotas que los abonos ya cubren enteras.
    fn cubrir_con_abonos(&self, id: i64) -> Res<usize> {
        let p = self.prestamo(id, Fecha::hoy())?;
        let reparto = repartir_abonos(&p.cuotas, &p.abonos_simples());
        let fecha = p.abonos.last().map_or_else(Fecha::hoy, |a| a.fecha);
        let cubiertas: Vec<i64> = p
            .cuotas
            .iter()
            .zip(&reparto)
            .filter(|(c, a)| !c.pagada && a.a_cobrar == 0)
            .map(|(c, _)| c.numero)
            .collect();
        self.atomico(|tx| {
            for n in &cubiertas {
                let monto = p.cuotas.iter().find(|c| c.numero == *n).map_or(0, |c| c.monto);
                marcar(tx, id, *n, fecha, monto)?;
            }
            Ok(())
        })?;
        self.sincronizar(id)?;
        Ok(cubiertas.len())
    }

    fn sincronizar(&self, id: i64) -> Res<bool> {
        let faltan: i64 = self
            .con
            .query_row(
                "SELECT COUNT(*) FROM cuotas WHERE prestamo_id = ? AND estado <> 'pagada'",
                [id],
                |f| f.get(0),
            )
            .map_err(texto_error)?;
        let fin = faltan == 0;
        self.con
            .execute(
                "UPDATE prestamos SET estado = ?, cerrado_en = ? WHERE id = ? AND estado <> 'cerrado_refinanciado'",
                params![if fin { "terminado" } else { "activo" }, fin.then(|| Fecha::hoy().iso()), id],
            )
            .map_err(texto_error)?;
        Ok(fin)
    }

    /// Cierra el préstamo y abre otro (por defecto, con el capital que falta).
    pub fn refinanciar(&self, id: i64, c: &Condiciones) -> Res<i64> {
        let p = self.abierto(id)?;
        if p.estado != Estado::Activo {
            return Err("Este préstamo ya está pagado.".into());
        }
        let plan = self.simular(None, c)?.plan;
        self.atomico(|tx| {
            let nuevo = insertar_prestamo(tx, p.cliente_id, c, &plan, Some(id))?;
            tx.execute(
                "UPDATE prestamos SET estado = 'cerrado_refinanciado', cerrado_en = ? WHERE id = ?",
                params![Fecha::hoy().iso(), id],
            )
            .map_err(texto_error)?;
            tx.execute(
                "INSERT INTO refinanciamientos (prestamo_origen_id, prestamo_nuevo_id, monto_nuevo, fecha, nota, creado_en)
                 VALUES (?,?,?,?,?,?)",
                params![id, nuevo, a_soles(c.monto), Fecha::hoy().iso(), c.notas.trim(), ahora()],
            )
            .map_err(texto_error)?;
            Ok(nuevo)
        })
    }

    // ----------------------------------------------------------- capital

    /// Deja las cuotas y abonos de un préstamo como estaban en `antes`.
    pub fn restaurar_prestamo(&self, antes: &Prestamo) -> Res<()> {
        self.atomico(|tx| {
            let paso = || -> rusqlite::Result<()> {
                for c in &antes.cuotas {
                    tx.execute(
                        "UPDATE cuotas SET fecha=?, monto=?, interes=?, estado=?, fecha_pago=?, abono_usado=?,
                           fecha_original=?, interes_a_capital=? WHERE prestamo_id=? AND numero=?",
                        params![
                            c.fecha.iso(), a_soles(c.monto), a_soles(c.interes),
                            if c.pagada { "pagada" } else { "pendiente" }, c.fecha_pago.map(Fecha::iso),
                            a_soles(c.abono_usado), c.fecha_original.map(Fecha::iso), c.al_capital, antes.id, c.numero
                        ],
                    )?;
                }
                let ultimo = antes.abonos.iter().map(|a| a.id).max().unwrap_or(0);
                tx.execute("DELETE FROM abonos WHERE prestamo_id=? AND id>?", [antes.id, ultimo])?;
                tx.execute(
                    "UPDATE prestamos SET interes_total=?, total_pagar=? WHERE id=?",
                    params![a_soles(antes.interes_total), a_soles(antes.total), antes.id],
                )?;
                Ok(())
            };
            paso().map_err(texto_error)
        })?;
        self.sincronizar(antes.id).map(drop)
    }

    fn anotar_capital(&self, tipo: &str, monto: i64, fecha: Fecha, nota: &str, reponer: Option<Fecha>, retiro: Option<i64>) -> Res<()> {
        self.con
            .execute(
                "INSERT INTO capital_movs (tipo, monto, fecha, nota, creado_en, reponer_el, retiro_id) VALUES (?,?,?,?,?,?,?)",
                params![tipo, a_soles(monto), fecha.iso(), nota.trim(), ahora(), reponer.map(Fecha::iso), retiro],
            )
            .map(drop)
            .map_err(texto_error)
    }

    fn dinero(&self) -> Res<Dinero> {
        let hoy = Fecha::hoy();
        Ok(informes::dinero(&self.movimientos()?, &self.retiros_de_ganancia()?, &informes::panel(&self.prestamos(hoy)?, hoy)))
    }

    pub fn agregar_capital(&self, monto: i64, fecha: Fecha, nota: &str) -> Res<()> {
        positivo(monto)?;
        let tipo = if self.movimientos()?.is_empty() { "inicial" } else { "extra" };
        self.anotar_capital(tipo, monto, fecha, nota, None, None)
    }

    /// Saca dinero del capital disponible. Con `reponer`, queda anotado que
    /// lo vas a devolver ese día.
    pub fn sacar_capital(&self, monto: i64, fecha: Fecha, nota: &str, reponer: Option<Fecha>) -> Res<()> {
        positivo(monto)?;
        let d = self.dinero()?;
        if monto > d.disponible {
            return Err(format!("Solo tienes {} de capital sin prestar.", formatear(d.disponible)));
        }
        if reponer.is_some_and(|r| r < fecha) {
            return Err("La fecha para reponerlo no puede ser anterior al retiro.".into());
        }
        self.anotar_capital("retiro", -monto, fecha, nota, reponer, None)
    }

    pub fn reponer_capital(&self, retiro: i64, monto: i64, fecha: Fecha) -> Res<()> {
        positivo(monto)?;
        let movs = self.movimientos()?;
        let falta = informes::por_reponer(&movs).into_iter().find(|r| r.id == retiro).map_or(0, |r| r.falta);
        if monto > falta {
            return Err(format!("Solo falta reponer {}.", formatear(falta)));
        }
        self.anotar_capital("reposicion", monto, fecha, "", None, Some(retiro))
    }

    /// Pasa ganancia ya cobrada al capital.
    pub fn ganancia_a_capital(&self, monto: i64, fecha: Fecha, nota: &str) -> Res<()> {
        self.hay_ganancia(monto)?;
        self.anotar_capital("ganancia", monto, fecha, nota, None, None)
    }

    pub fn sacar_ganancia(&self, monto: i64, fecha: Fecha, nota: &str) -> Res<()> {
        self.hay_ganancia(monto)?;
        self.con
            .execute(
                "INSERT INTO ganancia_retiros (monto, fecha, nota, creado_en) VALUES (?,?,?,?)",
                params![a_soles(monto), fecha.iso(), nota.trim(), ahora()],
            )
            .map(drop)
            .map_err(texto_error)
    }

    fn hay_ganancia(&self, monto: i64) -> Res<()> {
        positivo(monto)?;
        let g = self.dinero()?.ganancia;
        if monto > g { Err(format!("Tienes {} de ganancia.", formatear(g.max(0)))) } else { Ok(()) }
    }

    pub fn borrar_movimiento(&self, id: i64) -> Res<()> {
        if self.movimientos()?.iter().any(|m| m.retiro == Some(id)) {
            return Err("Ya repusiste parte de este retiro. Borra primero esas reposiciones.".into());
        }
        self.con.execute("DELETE FROM capital_movs WHERE id = ?", [id]).map(drop).map_err(texto_error)
    }

    pub fn borrar_retiro_de_ganancia(&self, id: i64) -> Res<()> {
        self.con.execute("DELETE FROM ganancia_retiros WHERE id = ?", [id]).map(drop).map_err(texto_error)
    }
}

fn positivo(monto: i64) -> Res<()> {
    if monto > 0 { Ok(()) } else { Err("Escribe un monto mayor a S/ 0.00.".into()) }
}

/// Guarda la fecha original solo la primera vez que se mueve.
fn mover_cuota(con: &Connection, id: i64, c: &Cuota, nueva: Fecha) -> Res<()> {
    if nueva == c.fecha {
        return Ok(());
    }
    con.execute(
        "UPDATE cuotas SET fecha = ?1, fecha_original = COALESCE(fecha_original, ?2) WHERE prestamo_id = ?3 AND numero = ?4",
        params![nueva.iso(), c.fecha.iso(), id, c.numero],
    )
    .map(drop)
    .map_err(texto_error)
}

fn destinar_interes(con: &Connection, id: i64, numero: i64, al_capital: bool) -> Res<()> {
    con.execute(
        "UPDATE cuotas SET interes_a_capital = ? WHERE prestamo_id = ? AND numero = ?",
        params![al_capital, id, numero],
    )
    .map(drop)
    .map_err(texto_error)
}

fn origen(c: &Condiciones) -> &'static str {
    if c.tasa.is_some() { "manual" } else { "automatica" }
}

fn marcar(con: &Connection, id: i64, numero: i64, fecha: Fecha, abono: i64) -> Res<()> {
    con.execute(
        "UPDATE cuotas SET estado='pagada', fecha_pago=?, abono_usado=? WHERE prestamo_id=? AND numero=?",
        params![fecha.iso(), a_soles(abono), id, numero],
    )
    .map(drop)
    .map_err(texto_error)
}

fn insertar_prestamo(
    con: &Connection, cliente: i64, c: &Condiciones, p: &Plan, viene_de: Option<i64>,
) -> Res<i64> {
    con.execute(
        "INSERT INTO prestamos (cliente_id, monto, tasa_pct, tasa_origen, frecuencia, num_cuotas,
           fecha_inicio, dias_totales, interes_total, total_pagar, cuota, estado, notas, refinanciado_de, creado_en, libre)
         VALUES (?,?,?,?,?,?,?,?,?,?,?,'activo',?,?,?,?)",
        params![
            cliente, a_soles(p.monto), p.tasa, origen(c), c.frecuencia.clave(), p.cuotas.len() as i64,
            c.inicio.iso(), p.dias, a_soles(p.interes_total), a_soles(p.total), a_soles(p.cuota),
            c.notas.trim(), viene_de, ahora(), c.libre
        ],
    )
    .map_err(|e| match e {
        rusqlite::Error::SqliteFailure(f, _) if f.code == rusqlite::ErrorCode::ConstraintViolation => {
            "Elige un cliente.".to_owned()
        }
        e => texto_error(e),
    })?;
    let id = con.last_insert_rowid();
    insertar_cuotas(con, id, p.cuotas.iter())?;
    Ok(id)
}

fn insertar_cuotas<'a>(con: &Connection, id: i64, cuotas: impl Iterator<Item = &'a Cuota>) -> Res<()> {
    let mut s = con
        .prepare_cached(
            "INSERT INTO cuotas (prestamo_id, numero, fecha, monto, interes, capital, estado)
             VALUES (?,?,?,?,?,?,'pendiente')",
        )
        .map_err(texto_error)?;
    for c in cuotas {
        s.execute(params![id, c.numero, c.fecha.iso(), a_soles(c.monto), a_soles(c.interes), a_soles(c.capital)])
            .map_err(texto_error)?;
    }
    Ok(())
}
