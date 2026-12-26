use nucleo::base::{Base, Cliente, Estado};
use nucleo::calculo::Frecuencia;
use nucleo::fecha::Fecha;
use nucleo::informes;
use nucleo::negocio::Condiciones;

fn hoy() -> Fecha {
    Fecha::hoy()
}
fn cond(monto: i64, cuotas: i64) -> Condiciones {
    Condiciones { monto, cuotas, frecuencia: Frecuencia::Semanal, inicio: hoy(), tasa: None, notas: String::new(), libre: false }
}
fn nueva() -> (Base, i64, i64) {
    let b = Base::en_memoria().unwrap();
    let c = b.guardar_cliente(&Cliente { nombre: "Rosa".into(), telefono: "987654321".into(), ..Default::default() }).unwrap();
    let p = b.crear_prestamo(c, &cond(20_000, 4)).unwrap();
    (b, c, p)
}

#[test]
fn abonos_y_cobros_cuadran() {
    let (b, _, p) = nueva();
    let ver = || b.prestamo(p, hoy()).unwrap();
    assert_eq!((ver().total, ver().cuota), (24_000, 6_000));
    assert_eq!(b.abonar(p, 10_000, hoy(), "").unwrap(), 1);
    assert_eq!(ver().resumen.pendiente, 14_000);
    // La cuota 2 ya tenía S/ 40 de abono: solo entran S/ 20 en efectivo.
    assert_eq!(b.cobrar(p, 2, hoy(), false).unwrap().efectivo, 2_000);
    assert_eq!(ver().resumen.pendiente, 12_000);
    assert_eq!(informes::cobrado_entre(&[ver()], hoy(), hoy()), 12_000);
    let abono = ver().abonos[0].id;
    assert!(b.borrar_abono(p, abono).is_err());
    b.deshacer_cobro(p, 2).unwrap();
    assert!(b.deshacer_cobro(p, 1).is_err());
    b.borrar_abono(p, abono).unwrap();
    assert_eq!((ver().resumen.pendiente, ver().resumen.pagadas), (24_000, 0));
    assert!(b.abonar(p, 24_001, hoy(), "").is_err());
    b.abonar(p, 24_000, hoy(), "").unwrap();
    assert_eq!(ver().estado, Estado::Terminado);
    assert_eq!((ver().resumen.capital_recuperado, ver().resumen.interes_cobrado), (20_000, 4_000));
}

#[test]
fn editar_respeta_lo_cobrado_y_refinanciar_cierra() {
    let (b, c, p) = nueva();
    b.cobrar(p, 1, hoy(), false).unwrap();
    b.editar_prestamo(p, &cond(20_000, 6)).unwrap();
    let v = b.prestamo(p, hoy()).unwrap();
    assert_eq!((v.cuotas.len(), v.cuotas[0].monto, v.total, v.resumen.pendiente), (6, 6_000, 26_000, 20_000));
    let nuevo = b.refinanciar(p, &cond(v.resumen.capital_pendiente, 2)).unwrap();
    assert!(b.cobrar(p, 2, hoy(), false).is_err());
    let todos = b.prestamos(hoy()).unwrap();
    let panel = informes::panel(&todos, hoy());
    assert_eq!((panel.activos, panel.capital_en_calle, panel.interes_ganado), (1, 15_000, 1_000));
    assert!(b.borrar_prestamo(p).is_err() && b.borrar_cliente(c).is_err());
    b.borrar_prestamo(nuevo).unwrap();
}

#[test]
fn respaldo_ida_y_vuelta_y_archivos_malos() {
    let dir = std::env::temp_dir().join(format!("prestamos-prueba-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut b = Base::abrir(&dir.join("a.db")).unwrap();
    let (otra, _, _) = nueva();
    let copia = dir.join("copia.db");
    otra.exportar(&copia).unwrap();
    std::fs::write(dir.join("malo.json"), "{}").unwrap();
    assert!(b.importar(&dir.join("malo.json"), &dir.join("seguro.db")).is_err());
    assert_eq!(b.importar(&copia, &dir.join("seguro.db")).unwrap(), (1, 1));
    // El .json de la app anterior, tal como lo descarga: con BOM y sangrado.
    use base64::Engine;
    let dentro = base64::engine::general_purpose::STANDARD.encode(std::fs::read(&copia).unwrap());
    let json = format!("\u{feff}{{\n  \"aplicacion\": \"prestamos-su\",\n  \"version\": 1,\n  \"base64\": \"{dentro}\"\n}}");
    std::fs::write(dir.join("anterior.json"), json).unwrap();
    assert_eq!(b.importar(&dir.join("anterior.json"), &dir.join("seguro.db")).unwrap(), (1, 1));
    drop(b);
    let b = Base::abrir(&dir.join("a.db")).unwrap();
    assert_eq!(b.prestamos(hoy()).unwrap()[0].cuotas.len(), 4);
    b.guardar_cliente(&Cliente { nombre: "Luis".into(), ..Default::default() }).unwrap();
    b.respaldo_diario(&dir.join("r"), hoy()).unwrap();
    assert_eq!(nucleo::respaldo::respaldos(&dir.join("r")), [hoy()]);
    drop(b);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn csv_y_whatsapp() {
    let (b, _, _) = nueva();
    b.guardar_cliente(&Cliente { nombre: "=SUM(1;2)".into(), ..Default::default() }).unwrap();
    assert!(informes::csv(&b, hoy()).unwrap().contains("\"'=SUM(1;2)\""));
    assert_eq!(informes::enlace_whatsapp("987 654 321", "a ñ").unwrap(), "https://wa.me/51987654321?text=a%20%C3%B1");
    assert!(informes::enlace_whatsapp("123", "").is_none());
}

#[test]
fn pago_parcial_aplazo_y_recargo() {
    let (b, _, p) = nueva();
    let ver = || b.prestamo(p, hoy()).unwrap();
    // Cuota de S/ 60: paga 25 y el resto en 5 días.
    assert!(b.cobrar_parte(p, 1, 6_000, hoy(), hoy().mas(5), false).is_err());
    assert_eq!(b.cobrar_parte(p, 1, 2_500, hoy(), hoy().mas(5), true).unwrap(), 3_500);
    let c = &informes::pendientes(&ver())[0];
    assert_eq!((c.numero, c.monto, c.fecha, c.aplazada), (1, 3_500, hoy().mas(5), true));
    assert_eq!(ver().resumen.pendiente, 21_500);
    assert_eq!(b.cobrar(p, 1, hoy(), true).unwrap().efectivo, 3_500);
    assert_eq!((ver().resumen.pendiente, ver().resumen.reinvertido), (18_000, 1_000));
    assert_eq!(informes::cobrado_entre(&[ver()], hoy(), hoy()), 6_000);
    // Aplazar la 2 una semana, con las siguientes y S/ 5 de recargo.
    let antes: Vec<_> = ver().cuotas.iter().map(|c| c.fecha).collect();
    assert!(b.aplazar(p, 2, antes[1], true, 0).is_err());
    b.aplazar(p, 2, antes[1].mas(7), true, 500).unwrap();
    let v = ver();
    assert_eq!(v.cuotas[3].fecha, antes[3].mas(7));
    assert_eq!((v.cuotas[1].monto, v.total, v.resumen.pendiente), (6_500, 24_500, 18_500));
    assert_eq!(v.cuotas[1].fecha_original, Some(antes[1]));
    assert!(!b.simular(Some(p), &cond(20_000, 4)).unwrap().avisos.is_empty());
    for n in 2..=4 {
        b.cobrar(p, n, hoy(), false).unwrap();
    }
    // Deshacer vuelve todo a como estaba, también los abonos.
    b.restaurar_prestamo(&v).unwrap();
    assert_eq!((ver().cuotas, ver().total, ver().estado, ver().resumen), (v.cuotas.clone(), v.total, v.estado, v.resumen.clone()));
    b.cobrar_parte(p, 2, 1_000, hoy(), hoy().mas(9), false).unwrap();
    b.restaurar_prestamo(&v).unwrap();
    assert_eq!((ver().cuotas, ver().abonos.len()), (v.cuotas.clone(), v.abonos.len()));
    for n in 2..=4 {
        b.cobrar(p, n, hoy(), false).unwrap();
    }
    let r = ver().resumen;
    assert_eq!((r.pendiente, r.capital_recuperado, r.interes_cobrado, r.capital_pendiente), (0, 20_000, 4_500, 0));
}

#[test]
fn capital_retiros_y_ganancia() {
    let (b, _, p) = nueva();
    let ver = || {
        let panel = informes::panel(&b.prestamos(hoy()).unwrap(), hoy());
        informes::dinero(&b.movimientos().unwrap(), &b.retiros_de_ganancia().unwrap(), &panel)
    };
    assert_eq!((ver().disponible, ver().sin_anotar), (0, 20_000));
    b.agregar_capital(70_000, hoy(), "").unwrap();
    assert_eq!((ver().capital, ver().prestado, ver().disponible), (70_000, 20_000, 50_000));
    // Saco 100 de los 500 y los repongo en dos partes.
    b.sacar_capital(10_000, hoy(), "Medicinas", Some(hoy().mas(10))).unwrap();
    assert_eq!(ver().disponible, 40_000);
    assert!(b.sacar_capital(40_001, hoy(), "", None).is_err());
    let r = informes::por_reponer(&b.movimientos().unwrap());
    assert_eq!((r.len(), r[0].falta, r[0].fecha), (1, 10_000, hoy().mas(10)));
    b.reponer_capital(r[0].id, 4_000, hoy()).unwrap();
    assert!(b.reponer_capital(r[0].id, 6_001, hoy()).is_err());
    assert!(b.borrar_movimiento(r[0].id).is_err());
    b.reponer_capital(r[0].id, 6_000, hoy()).unwrap();
    assert!(informes::por_reponer(&b.movimientos().unwrap()).is_empty());
    assert_eq!(ver().disponible, 50_000);
    // Cuota normal: el interés es ganancia. Con la opción, va al capital.
    b.cobrar(p, 1, hoy(), false).unwrap();
    assert_eq!((ver().capital, ver().ganancia, ver().total()), (70_000, 1_000, 71_000));
    b.cobrar(p, 2, hoy(), true).unwrap();
    assert_eq!((ver().capital, ver().ganancia, ver().disponible), (71_000, 1_000, 61_000));
    b.deshacer_cobro(p, 2).unwrap();
    assert_eq!(ver().capital, 70_000);
    assert!(b.sacar_ganancia(1_001, hoy(), "").is_err());
    b.sacar_ganancia(400, hoy(), "").unwrap();
    b.ganancia_a_capital(600, hoy(), "").unwrap();
    assert_eq!((ver().capital, ver().ganancia, ver().total()), (70_600, 0, 70_600));
}

#[test]
fn prestamo_familiar_con_pagos_libres() {
    let (b, cliente, _) = nueva();
    let libre = Condiciones { libre: true, inicio: Fecha::SIN_LIMITE, ..cond(30_000, 9) };
    let p = b.crear_prestamo(cliente, &libre).unwrap();
    let ver = || b.prestamo(p, hoy()).unwrap();
    assert_eq!((ver().total, ver().interes_total, ver().cuotas.len(), ver().libre), (30_000, 0, 1, true));
    b.abonar(p, 2_000, hoy().mas(-3), "").unwrap();
    b.abonar(p, 5_050, hoy().mas(-1), "Yape").unwrap();
    let v = ver();
    assert_eq!((v.resumen.pendiente, v.resumen.vencidas, v.resumen.capital_pendiente), (22_950, 0, 22_950));
    assert_eq!(informes::pagos_con_saldo(&v).iter().map(|x| x.1).collect::<Vec<_>>(), [28_000, 22_950]);
    assert!(informes::estado_de_cuenta(&v, "").contains("quedó en S/ 229.50"));
    // Subir el monto conserva los pagos; bajarlo de lo ya pagado, no.
    b.editar_prestamo(p, &Condiciones { monto: 40_000, ..libre.clone() }).unwrap();
    assert_eq!((ver().resumen.pendiente, ver().abonos.len(), ver().libre), (32_950, 2, true));
    assert!(b.editar_prestamo(p, &Condiciones { monto: 7_000, ..libre }).is_err());
    b.abonar(p, 32_950, hoy(), "").unwrap();
    assert_eq!((ver().resumen.pendiente, ver().estado), (0, nucleo::base::Estado::Terminado));
}

#[test]
fn ganancias_por_periodo_cuadran() {
    let (b, c, p) = nueva();
    let otro = b.crear_prestamo(c, &cond(33_333, 7)).unwrap();
    b.cobrar(p, 1, hoy().mas(-40), false).unwrap();
    b.abonar(p, 7_777, hoy().mas(-3), "").unwrap();
    b.cobrar(p, 3, hoy(), false).unwrap();
    b.cobrar_parte(otro, 1, 1_111, hoy().mas(-3), hoy().mas(4), false).unwrap();
    b.cobrar(otro, 1, hoy(), true).unwrap();
    let todos = b.prestamos(hoy()).unwrap();
    let lista = informes::entradas(&todos);
    let (interes, cobrado) = informes::ganado(&lista, hoy().mas(-90), hoy());
    // Lo mismo que dicen el panel y cada préstamo.
    assert_eq!(interes, informes::panel(&todos, hoy()).interes_ganado);
    assert_eq!(cobrado, informes::cobrado_entre(&todos, hoy().mas(-90), hoy()));
    assert!(lista.iter().all(|e| e.interes >= 0 && e.interes <= e.monto && e.monto > 0));
    // Los tramos no pierden ni repiten días.
    for (desde, hasta, n) in [
        (hoy().mas(-6), hoy(), 7),
        (Fecha::de(2026, 1, 1), Fecha::de(2026, 12, 31), 12),
        (Fecha::de(2026, 1, 20), Fecha::de(2026, 3, 5), 3),
    ] {
        let t = informes::tramos(desde, hasta);
        assert_eq!((t.len(), t[0].0, t[t.len() - 1].1), (n, desde, hasta));
        assert!(t.windows(2).all(|w| w[0].1.mas(1) == w[1].0));
    }
    let suma: i64 = informes::tramos(hoy().mas(-90), hoy()).iter().map(|(d, h)| informes::ganado(&lista, *d, *h).0).sum();
    assert_eq!(suma, interes);
}

#[test]
fn recordatorios_solo_si_falta_cobrar() {
    let (b, _, p) = nueva();
    let aviso = |dia: Fecha, repaso| informes::aviso(&informes::panel(&b.prestamos(dia).unwrap(), dia), &[], dia, repaso);
    let toca = b.prestamo(p, hoy()).unwrap().cuotas[0].fecha;
    assert_eq!(aviso(toca, false).unwrap(), ("Buenos días. Hoy cobras S/ 60.00".into(), "Rosa: S/ 60.00".into()));
    assert_eq!(aviso(toca, true).unwrap().0, "Te falta cobrar S/ 60.00");
    assert_eq!(aviso(toca.mas(2), true).unwrap().1, "Rosa: S/ 60.00 (2 días tarde)");
    // Con una parte cobrada, recuerda solo lo que falta.
    b.cobrar_parte(p, 1, 2_500, toca, toca, false).unwrap();
    assert_eq!(aviso(toca, true).unwrap().0, "Te falta cobrar S/ 35.00");
    b.cobrar(p, 1, toca, false).unwrap();
    assert_eq!((aviso(toca, false), aviso(toca, true)), (None, None));
}

#[test]
fn un_mensaje_por_cliente() {
    let (b, c, _) = nueva();
    b.crear_prestamo(c, &cond(10_000, 1)).unwrap();
    let otro = b.guardar_cliente(&Cliente { nombre: "Luis {monto}".into(), ..Default::default() }).unwrap();
    b.crear_prestamo(otro, &cond(10_000, 2)).unwrap();
    let todos: Vec<_> = b.prestamos(hoy()).unwrap().iter().filter_map(|p| informes::pendientes(p).into_iter().next()).collect();
    let lista = informes::recados(&todos);
    assert_eq!((todos.len(), lista.len()), (3, 2));
    let de = |id| lista.iter().find(|r| r.primero.cliente_id == id).unwrap();
    assert_eq!((de(c).cuotas, de(c).monto), (2, todos.iter().filter(|x| x.cliente_id == c).map(|x| x.monto).sum()));
    let base = informes::mensaje_base("Mi tienda");
    let dia = de(c).primero.fecha;
    let t = informes::redactar(&base, de(c), dia);
    assert!(t.starts_with("Hola Rosa, te escribo de Mi tienda.") && t.contains("(2 cuotas), que vence hoy") && !t.contains('{'), "{t}");
    assert!(informes::redactar(&base, de(c), dia.mas(1)).contains("venció el"));
    let t = informes::redactar("{nombre}: {cuota}, {cuando}", de(otro), de(otro).primero.fecha.mas(-1));
    assert_eq!(t, "Luis {monto}: cuota 1 de 2, vence mañana");
}
