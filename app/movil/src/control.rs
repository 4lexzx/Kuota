//! Une la interfaz con el núcleo: escucha los toques, guarda y repinta.

use crate::actualizar;
use crate::nube::{Copia, Cuenta, Fallo, Hecho, Servidor};
use crate::plataforma;
use crate::*;
use nucleo::base::{Base, Cliente, Estado, Prestamo, Res};
use nucleo::calculo::{tasa_automatica, Frecuencia, MAX_CUOTAS};
use nucleo::dinero::{editable, formatear, leer_centimos, leer_soles, porcentaje, sin_simbolo};
use nucleo::fecha::{dias_del_mes, nombre_mes, Fecha};
use nucleo::informes::{self, suma, PorCobrar};
use nucleo::negocio::Condiciones;
use nucleo::respaldo::respaldos;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel, Weak};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// Lo que hará el botón de la hoja inferior.
#[derive(Clone)]
enum Pendiente {
    /// Todo, una parte o aplazar, según la pestaña elegida en la hoja.
    Cobrar(i64, i64),
    Abonar,
    Meter,
    Sacar,
    Reponer(i64),
    GananciaACapital,
    SacarGanancia,
    Deshacer(i64),
    BorrarPrestamo,
    BorrarAbono(i64),
    BorrarMovimiento(i64),
    BorrarCliente,
    Importar(PathBuf),
    /// Teléfono y nube tienen datos distintos: ¿con cuáles se queda?
    Nube(Copia),
    Salir,
    /// Elegir desde qué día hasta qué día ver las ganancias.
    Rango,
    SinCuenta,
}

enum Reversible {
    /// Cómo estaba el préstamo antes.
    Prestamo(Box<Prestamo>),
    Importacion,
}

/// Si se tarda más que esto en volver de WhatsApp, ya no se abre el siguiente chat solo.
const TURNO: u64 = 300;
const GUIA: &str = "guia-vista";

pub struct Control {
    app: Weak<App>,
    carpeta: PathBuf,
    base: RefCell<Base>,
    prestamos: RefCell<Vec<Prestamo>>,
    clientes: RefCell<Vec<Cliente>>,
    prestamo: Cell<i64>,
    cliente: Cell<i64>,
    mes: Cell<(i32, u32)>,
    /// Lo que muestran Ganancias e Historial: clase (0 semana, 1 mes, 2 año, 3 días), desde y hasta.
    periodo: Cell<(i32, Fecha, Fecha)>,
    /// Los recordatorios ya se programaron desde que se abrió la app.
    avisado: Cell<bool>,
    hoy: Cell<Fecha>,
    pendiente: RefCell<Option<Pendiente>>,
    reversible: RefCell<Option<Reversible>>,
    dinero: Cell<informes::Dinero>,
    /// Fecha que puso la app sola: cambia con la frecuencia si no se tocó.
    inicio_auto: RefCell<SharedString>,
    nube: Option<Servidor>,
    cuenta: RefCell<Option<Cuenta>>,
    reloj_nube: slint::Timer,
    /// Recordatorios uno tras otro: cuándo se abrió el último chat.
    turno: Cell<Option<std::time::Instant>>,
    reloj_turno: slint::Timer,
    /// Hay un envío en curso, y si algo cambió mientras tanto.
    enviando: Cell<bool>,
    otra_vez: Cell<bool>,
    /// Ya se preguntó con qué datos quedarse: no insistir hasta que lo pida.
    sin_elegir: Cell<bool>,
    /// Cuándo se buscó una versión nueva por última vez.
    buscado: Cell<Option<std::time::Instant>>,
}

thread_local! {
    static CONTROL: RefCell<Option<Rc<Control>>> = const { RefCell::new(None) };
}

/// Ejecuta algo en el hilo de la interfaz (los avisos de Java llegan en otro).
pub fn en_pantalla(f: impl FnOnce(&Control) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(c) = CONTROL.with_borrow(Clone::clone) {
            f(&c);
        }
    });
}

fn modelo<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(v))
}

/// Monto breve para gráficos: "350", "1.2k".
fn corto(c: i64) -> String {
    let s = c as f64 / 100.0;
    let recortar = |x: f64, u: &str| format!("{}{u}", format!("{x:.1}").trim_end_matches(".0"));
    match s {
        s if s >= 999_950.0 => recortar(s / 1e6, "M"),
        s if s >= 1_000.0 => recortar(s / 1e3, "k"),
        s => format!("{s:.0}"),
    }
}

/// El periodo que contiene un día: su semana (de lunes a domingo), mes o año.
fn periodo_de(clase: i32, dia: Fecha) -> (i32, Fecha, Fecha) {
    let (a, m, _) = dia.partes();
    match clase {
        0 => {
            let lunes = dia.mas(-(dia.dia_semana() as i32));
            (0, lunes, lunes.mas(6))
        }
        2 => (2, Fecha::de(a, 1, 1), Fecha::de(a, 12, 31)),
        _ => (1, Fecha::de(a, m, 1), Fecha::de(a, m, dias_del_mes(a, m))),
    }
}

/// El siguiente número "redondo" (1, 2, 5, 10, 20…) para la escala.
fn tope(centimos: i64) -> i64 {
    let mut base = 1000;
    loop {
        for n in [1, 2, 5] {
            if base * n >= centimos {
                return base * n;
            }
        }
        base *= 10;
    }
}

/// "3 dic"
fn dia_mes(f: Fecha) -> String {
    f.corta().split_once(' ').map_or(String::new(), |(_, r)| r.into())
}

fn parte(a: i64, total: i64) -> f32 {
    if total > 0 { (a as f64 / total as f64) as f32 } else { 0.0 }
}

/// Minúsculas y sin tildes, para buscar "maria" y encontrar "María".
fn simple(t: &str) -> String {
    t.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' => 'a', 'é' => 'e', 'í' => 'i', 'ó' => 'o', 'ú' | 'ü' => 'u', 'ñ' => 'n',
            c => c,
        })
        .collect()
}

fn iniciales(nombre: &str) -> String {
    nombre.split_whitespace().take(2).filter_map(|p| p.chars().find(|c| c.is_alphanumeric())).flat_map(char::to_uppercase).collect()
}

fn plural(n: i64, uno: &str, varios: &str) -> String {
    format!("{n} {}", if n == 1 { uno } else { varios })
}

/// "Hoy", "3 días tarde", "sáb 2 ene".
fn cuando(c: &PorCobrar, hoy: Fecha) -> String {
    match c.fecha.0 - hoy.0 {
        _ if c.fecha == Fecha::SIN_LIMITE => "Pagos libres".into(),
        0 => "Hoy".into(),
        1 => "Mañana".into(),
        -1 => "1 día tarde".into(),
        n if n < 0 => format!("{} días tarde", -n),
        2..=7 => c.fecha.corta(),
        _ => c.fecha.local(),
    }
}

fn fila_cobro(c: &PorCobrar, hoy: Fecha) -> FilaCobro {
    let atrasada = c.fecha < hoy;
    FilaCobro {
        tipo: 1,
        prestamo: c.prestamo as i32,
        numero: c.numero as i32,
        cliente: c.cliente.as_str().into(),
        iniciales: iniciales(&c.cliente).into(),
        detalle: match (c.libre, c.dado) {
            (true, _) => cuando(c, hoy),
            (_, 0) => format!("{} · cuota {}/{}", cuando(c, hoy), c.numero, c.de),
            (_, dado) => format!("{} · ya dio {}", cuando(c, hoy), formatear(dado)),
        }.into(),
        monto: formatear(c.monto).into(),
        interes: if c.interes > 0 { format!("Ganas {}", formatear(c.interes)).into() } else { "".into() },
        tono: if atrasada { 2 } else { 0 },
    }
}

fn nombre_mov(tipo: &str) -> &'static str {
    match tipo {
        "retiro" => "Sacaste capital",
        "inicial" => "Capital inicial",
        "reposicion" => "Repusiste capital",
        "ganancia" => "Ganancia a capital",
        _ => "Metiste capital",
    }
}

fn etiqueta(p: &Prestamo) -> (String, i32) {
    match p.estado {
        Estado::Terminado => ("Pagado".into(), 1),
        Estado::Refinanciado => ("Refinanciado".into(), 0),
        Estado::Activo if p.resumen.vencidas > 0 => {
            (format!("{} d tarde", p.resumen.atraso), 2)
        }
        Estado::Activo => ("Al día".into(), 1),
    }
}

fn fila_prestamo(p: &Prestamo) -> FilaPrestamo {
    let r = &p.resumen;
    let (etiqueta, tono) = etiqueta(p);
    let monto = if p.estado == Estado::Activo { r.pendiente } else { p.total };
    FilaPrestamo {
        id: p.id as i32,
        cliente: p.cliente.as_str().into(),
        detalle: if p.interes_total > 0 {
            format!("Capital {} + interés {}", sin_simbolo(p.monto), sin_simbolo(p.interes_total)).into()
        } else {
            "Sin interés".into()
        },
        monto: formatear(monto).into(),
        de_total: if p.estado == Estado::Activo { format!("de {}", sin_simbolo(p.total)).into() } else { "".into() },
        etiqueta: etiqueta.into(),
        tono,
        hecho: p.estado != Estado::Activo,
        avance: if p.estado == Estado::Refinanciado { 0.0 } else { parte(p.total - r.pendiente, p.total) },
    }
}

pub fn conectar(app: &App, carpeta: &Path) {
    let hoy = Fecha::hoy();
    let (base, fallo) = match Base::abrir(&carpeta.join(ARCHIVO)) {
        Ok(b) => (b, None),
        // Sin acceso al archivo no se finge normalidad: se avisa y no se guarda.
        Err(e) => (Base::en_memoria().expect("SQLite en memoria"), Some(e)),
    };
    let copia = if fallo.is_none() { base.respaldo_diario(&carpeta.join("respaldos"), hoy).err() } else { None };
    let (anio, mes, dia) = hoy.partes();
    let c = Rc::new(Control {
        app: app.as_weak(),
        carpeta: carpeta.to_owned(),
        base: RefCell::new(base),
        prestamos: RefCell::default(),
        clientes: RefCell::default(),
        prestamo: Cell::new(0),
        cliente: Cell::new(0),
        mes: Cell::new((anio, mes)),
        periodo: Cell::new(periodo_de(1, hoy)),
        avisado: Cell::default(),
        hoy: Cell::new(hoy),
        pendiente: RefCell::default(),
        reversible: RefCell::new(None),
        dinero: Cell::default(),
        inicio_auto: RefCell::default(),
        // Si la base no abrió, lo que hay en memoria no debe llegar a la nube.
        nube: if fallo.is_none() { Servidor::de_la_app() } else { None },
        cuenta: RefCell::new(Cuenta::leer(carpeta)),
        reloj_nube: slint::Timer::default(),
        turno: Cell::default(),
        reloj_turno: slint::Timer::default(),
        enviando: Cell::default(),
        otra_vez: Cell::default(),
        sin_elegir: Cell::default(),
        buscado: Cell::default(),
    });
    CONTROL.set(Some(c.clone()));

    app.global::<Datos>().set_version(env!("CARGO_PKG_VERSION").into());
    app.global::<Datos>().set_dia_elegido(dia as i32);
    c.leer_ajustes();
    c.pintar_cuenta("", false);
    c.refrescar();
    c.dar_bienvenida();
    c.dar_guia();
    actualizar::limpiar(carpeta);
    c.buscar_version(false);
    if plataforma::pidio_avisar() {
        c.abrir_avisar();
    }
    if let Some(e) = fallo {
        app.invoke_avisar(format!("No se pudo abrir tu base de datos. Lo que registres no se guardará. {e}").into(), false);
    } else if let Some(e) = copia {
        app.invoke_avisar(format!("No se pudo hacer la copia automática. {e}").into(), false);
    }

    let a = app.global::<Acciones>();
    macro_rules! al {
        ($evento:ident, |$c:ident $(, $arg:ident)*| $cuerpo:expr) => {{
            let c = c.clone();
            a.$evento(move |$($arg),*| {
                let $c = &c;
                $cuerpo
            });
        }};
    }
    al!(on_cobrar, |c, p, n| c.pedir_cobro(p.into(), n.into()));
    al!(on_abrir_avisar, |c| c.abrir_avisar());
    al!(on_elegir_avisar, |c| {
        c.parar_turno();
        c.pintar_avisar();
    });
    al!(on_avisar_uno, |c, id| {
        c.parar_turno();
        c.avisar_a(id.into());
    });
    al!(on_avisar_todos, |c| c.avisar_siguiente());
    al!(on_parar_avisar, |c| c.parar_turno());
    al!(on_guardar_mensaje, |c| c.guardar_mensaje());
    al!(on_mensaje_de_antes, |c| {
        c.ajustar("mensajeCobro", "");
        c.leer_mensaje();
        c.pintar_avisar();
    });
    al!(on_cambiar_avisar, |c, si| {
        c.ajustar("avisarClientes", if si { "1" } else { "0" });
        // Van con el aviso de la mañana: sin él, no saldrían.
        if si && !c.ui().get_a_aviso() {
            c.ui().set_a_aviso(true);
            c.ajustar("recordatorios", "1");
            plataforma::avisos(true);
        }
    });
    al!(on_deshacer, |c| c.deshacer());
    al!(on_abrir_prestamo, |c, id| c.abrir_prestamo(id.into()));
    al!(on_abrir_cliente, |c, id| c.abrir_cliente(id.into()));
    al!(on_filtrar_prestamos, |c, _t, _f| c.pintar_prestamos());
    al!(on_filtrar_clientes, |c, _t| c.pintar_clientes());
    al!(on_mover_mes, |c, d| c.mover_mes(d));
    al!(on_elegir_periodo, |c, i| c.elegir_periodo(i));
    al!(on_mover_periodo, |c, d| c.mover_periodo(d));
    al!(on_filtrar_historial, |c, _i| c.pintar_periodo());
    al!(on_elegir_dia, |c, d| {
        c.ui().global::<Datos>().set_dia_elegido(d);
        c.pintar_calendario();
    });
    al!(on_tocar_cuota, |c, n| c.tocar_cuota(n.into()));
    al!(on_nuevo_prestamo, |c, id| c.nuevo_prestamo(id.into()));
    al!(on_editar_prestamo, |c| c.llenar_formulario(1));
    al!(on_refinanciar, |c| c.llenar_formulario(2));
    al!(on_abonar, |c| c.pedir_abono());
    al!(on_borrar_prestamo, |c| c.confirmar(
        Pendiente::BorrarPrestamo, "¿Borrar este préstamo?", "Se borra con todas sus cuotas. No se puede deshacer.", "Borrar", true));
    al!(on_borrar_abono, |c, id| c.confirmar(
        Pendiente::BorrarAbono(id.into()), "¿Borrar este abono?", "Las cuotas que cubría vuelven a quedar pendientes.", "Borrar", true));
    al!(on_borrar_movimiento, |c, id| c.confirmar(
        Pendiente::BorrarMovimiento(id.into()), "¿Borrar este movimiento?", "Tu capital total cambiará.", "Borrar", true));
    al!(on_borrar_cliente, |c| c.confirmar(
        Pendiente::BorrarCliente, "¿Borrar este cliente?", "No tiene préstamos. No se puede deshacer.", "Borrar", true));
    al!(on_estado_de_cuenta, |c| if let Some(p) = c.actual() {
        c.enviar(&p.telefono, &informes::estado_de_cuenta(&p, &c.negocio()));
    });
    al!(on_escribir_cliente, |c| c.escribir_cliente());
    al!(on_nuevo_cliente, |c| c.formulario_cliente(&Cliente::default()));
    al!(on_editar_cliente, |c| {
        let id = c.cliente.get();
        let cliente = c.clientes.borrow().iter().find(|x| x.id == id).cloned();
        if let Some(x) = cliente {
            c.formulario_cliente(&x);
        }
    });
    al!(on_guardar_cliente, |c| c.guardar_cliente());
    al!(on_buscar_cliente, |c, t| c.sugerir(&t));
    al!(on_simular, |c| c.simular());
    al!(on_guardar_prestamo, |c| c.guardar_prestamo());
    al!(on_meter_capital, |c| {
        c.confirmar(Pendiente::Meter, "Meter dinero", "", "Meter", false);
        c.pedir("¿Cuánto?", "", "Fecha", "Nota");
    });
    al!(on_sacar_capital, |c| {
        let texto = format!("Tienes {} para prestar", formatear(c.dinero.get().disponible));
        c.confirmar(Pendiente::Sacar, "Sacar dinero", &texto, "Sacar", false);
        c.pedir("¿Cuánto sacas?", "", "Fecha", "¿Para qué?");
        c.opcion("Lo voy a reponer", "");
    });
    al!(on_reponer, |c, id| {
        let movs = c.base.borrow().movimientos().unwrap_or_default();
        if let Some(r) = informes::por_reponer(&movs).into_iter().find(|r| r.id == i64::from(id)) {
            c.confirmar(Pendiente::Reponer(r.id), "Reponer capital", &format!("Te falta devolver {}.", formatear(r.falta)), "Reponer", false);
            c.pedir("¿Cuánto repones?", &editable(r.falta), "Fecha", "");
        }
    });
    al!(on_ganancia_a_capital, |c| {
        let g = c.dinero.get().ganancia;
        c.confirmar(Pendiente::GananciaACapital, "Pasar ganancia a capital", &format!("Tienes {} de ganancia.", formatear(g)), "Pasar a capital", false);
        c.pedir("¿Cuánto?", &editable(g), "Fecha", "");
    });
    al!(on_sacar_ganancia, |c| {
        let g = c.dinero.get().ganancia;
        c.confirmar(Pendiente::SacarGanancia, "Sacar ganancia", &format!("Tienes {}. Sacarla no toca tu capital.", formatear(g)), "Sacar", false);
        c.pedir("¿Cuánto sacas?", "", "Fecha", "Nota");
    });
    al!(on_calcular_hoja, |c| c.calcular_hoja());
    al!(on_desde_hoy, |c, d| c.hoy.get().mas(d).local().into());
    al!(on_aceptar_hoja, |c| c.aceptar());
    al!(on_mover_fecha, |c, t, d| Fecha::leer_local(&t).unwrap_or(c.hoy.get()).mas(d).local().into());
    {
        let c = c.clone();
        app.on_h_ver(move || {
            let id = match *c.pendiente.borrow() {
                Some(Pendiente::Cobrar(id, _)) => id,
                _ => c.prestamo.get(),
            };
            c.ui().invoke_volver();
            c.abrir_prestamo(id);
        });
    }
    {
        let c = c.clone();
        app.on_h_recordar(move || {
            let que = c.pendiente.borrow().clone();
            if let Some(Pendiente::Cobrar(id, n)) = que {
                c.recordar(id, n);
            } else if let Some(p) = c.actual() {
                c.enviar(&p.telefono, &informes::estado_de_cuenta(&p, &c.negocio()));
            }
        });
    }
    al!(on_guardar_ajustes, |c| c.guardar_ajustes());
    al!(on_cambiar_tema, |c, t| c.ajustar("tema", &t.to_string()));
    al!(on_cambiar_sonido, |c, si| {
        c.ajustar("sonidos", if si { "1" } else { "0" });
        c.sonar("cobro");
    });
    al!(on_cambiar_aviso, |c, si| {
        c.ajustar("recordatorios", if si { "1" } else { "0" });
        plataforma::avisos(si);
    });
    al!(on_sin_cuenta, |c| c.confirmar(
        Pendiente::SinCuenta,
        "¿Seguir sin cuenta?",
        "Tus datos se guardarán solo en este celular, no en la nube. Si lo pierdes, lo cambias o borras la app, no podrás recuperarlos.\n\nPuedes entrar cuando quieras desde Ajustes.",
        "Seguir sin cuenta",
        false,
    ));
    al!(on_guia_vista, |c| {
        let _ = std::fs::write(c.carpeta.join(GUIA), "");
    });
    al!(on_buscar_version, |c| c.buscar_version(true));
    al!(on_actualizar, |c| c.actualizar());
    al!(on_exportar, |c| c.exportar());
    al!(on_exportar_excel, |c| c.exportar_excel());
    al!(on_importar, |_c| plataforma::elegir_archivo());
    al!(on_entrar, |c| c.entrar());
    al!(on_entrar_google, |c| c.entrar_google());
    al!(on_olvide, |c| c.olvide());
    al!(on_sincronizar, |c| {
        c.sin_elegir.set(false);
        c.sincronizar();
    });
    al!(on_salir, |c| c.confirmar(Pendiente::Salir, "¿Salir de tu cuenta?", "Tus datos siguen en este celular, pero ya no se guardarán en la nube.", "Salir", true));
    al!(on_restaurar, |c, i| {
        if let Some(f) = respaldos(&c.carpeta.join("respaldos")).get(i as usize) {
            c.confirmar(
                Pendiente::Importar(c.carpeta.join("respaldos").join(format!("{}.db", f.iso()))),
                &format!("¿Volver al {}?", f.local()),
                "Tus datos quedarán como estaban al empezar ese día. Lo que registraste después se quita.",
                "Restaurar", true);
        }
    });
}

fn contar(e: Fallo) -> String {
    match e {
        Fallo::SinInternet => "No hay conexión a internet.".into(),
        Fallo::SesionVencida => "Vuelve a entrar en tu cuenta.".into(),
        Fallo::Otro(t) => t,
    }
}

impl Control {
    fn ui(&self) -> App {
        self.app.unwrap()
    }

    fn sonar(&self, cual: &str) {
        if self.ui().get_a_sonido() {
            plataforma::sonar(cual);
        }
    }

    fn avisar(&self, texto: &str) {
        self.reversible.replace(None);
        self.ui().invoke_avisar(texto.into(), false);
    }

    fn avisar_deshacer(&self, texto: &str, r: Reversible) {
        self.reversible.replace(Some(r));
        self.ui().invoke_avisar(texto.into(), true);
    }

    fn negocio(&self) -> String {
        self.base.borrow().ajuste("nombreNegocio").filter(|n| n != "Mi negocio").unwrap_or_default()
    }

    fn ajustar(&self, clave: &str, valor: &str) {
        if let Err(e) = self.base.borrow().guardar_ajuste(clave, valor) {
            self.avisar(&e);
        }
    }

    fn actual(&self) -> Option<Prestamo> {
        let id = self.prestamo.get();
        self.prestamos.borrow().iter().find(|p| p.id == id).cloned()
    }

    // ------------------------------------------------------------ pintar

    /// Vuelve a leer la base y repinta todo lo que depende de ella.
    fn refrescar(&self) {
        let hoy = self.hoy.get();
        let leido = {
            let b = self.base.borrow();
            b.prestamos(hoy).and_then(|p| Ok((p, b.clientes()?)))
        };
        match leido {
            Ok((p, c)) => {
                self.prestamos.replace(p);
                self.clientes.replace(c);
            }
            Err(e) => return self.avisar(&e),
        }
        self.pintar_inicio();
        self.pintar_calendario();
        self.pintar_prestamos();
        self.pintar_clientes();
        self.pintar_prestamo();
        self.pintar_cliente();
        self.pintar_avisar();
        let lista = respaldos(&self.carpeta.join("respaldos"));
        self.ui().global::<Datos>().set_respaldos(modelo(lista.iter().map(|f| f.local().into()).collect()));
        self.programar_nube(4);
        // El primer permiso se pide cuando ya hay algo que recordar.
        if self.ui().get_a_aviso() && !self.prestamos.borrow().is_empty() && !self.avisado.replace(true) {
            plataforma::avisos(true);
        }
    }

    fn pintar_inicio(&self) {
        let (ui, hoy) = (self.ui(), self.hoy.get());
        let d = ui.global::<Datos>();
        let prestamos = self.prestamos.borrow();
        let p = informes::panel(&prestamos, hoy);
        let negocio = self.negocio();
        let (_, mes, dia) = hoy.partes();
        let nombre = ["Lunes", "Martes", "Miércoles", "Jueves", "Viernes", "Sábado", "Domingo"][hoy.dia_semana()];
        let mes_nombre = nombre_mes(0, mes).trim_end_matches(" 0").to_lowercase();
        let movs = self.base.borrow().movimientos().unwrap_or_default();
        let retiros = self.base.borrow().retiros_de_ganancia().unwrap_or_default();
        let reponer = informes::por_reponer(&movs);
        let k = informes::dinero(&movs, &retiros, &p);
        self.dinero.set(k);
        let cerca = reponer.first().filter(|r| r.fecha <= hoy.mas(3));
        d.set_inicio(Inicio {
            negocio: if negocio.is_empty() { "Kuota".into() } else { negocio.into() },
            fecha: format!("{nombre} {dia} de {mes_nombre}").into(),
            activos: plural(p.activos as i64, "préstamo activo", "préstamos activos").into(),
            interes: formatear(p.interes_ganado).into(),
            interes_nota: if k.ganancia == p.interes_ganado { "En total".into() } else { format!("Sin sacar {}", formatear(k.ganancia)).into() },
            por_ganar: formatear(p.interes_por_cobrar).into(),
            atrasadas: if p.vencidas.is_empty() {
                "".into()
            } else {
                plural(p.vencidas.len() as i64, "atrasada", "atrasadas").into()
            },
            atrasadas_monto: formatear(suma(&p.vencidas)).into(),
            reponer: cerca.map_or(String::new(), |r| match r.fecha.0 - hoy.0 {
                0 => "Repones hoy".into(),
                1 => "Repones mañana".into(),
                n if n > 1 => format!("Repones en {n} días"),
                _ => "Te falta reponer".into(),
            }).into(),
            reponer_tarde: cerca.is_some_and(|r| r.fecha < hoy),
            reponer_monto: cerca.map_or(String::new(), |r| formatear(r.falta)).into(),
            vacio: prestamos.is_empty(),
        });
        // Lo próximo de cada préstamo, con lo atrasado primero.
        let mut proximos: Vec<PorCobrar> =
            prestamos.iter().filter_map(|p| informes::pendientes(p).into_iter().min_by_key(|c| c.fecha)).collect();
        proximos.sort_by(|a, b| (a.fecha, &a.cliente).cmp(&(b.fecha, &b.cliente)));
        let mut filas = vec![];
        if !prestamos.is_empty() {
            // Lo de hoy va aparte y completo; lo atrasado ya tiene su aviso arriba.
            let de_hoy = suma(&p.hoy);
            filas.push(FilaCobro {
                cliente: "Para hoy".into(),
                monto: if de_hoy > 0 { formatear(de_hoy).into() } else { "".into() },
                ..Default::default()
            });
            filas.extend(p.hoy.iter().map(|c| fila_cobro(c, hoy)));
            if p.hoy.is_empty() {
                let cobrado = informes::cobrado_entre(&prestamos, hoy, hoy);
                let nota = if cobrado > 0 { format!("Listo. Hoy cobraste {}", formatear(cobrado)) } else { "Hoy no te toca cobrar".into() };
                filas.push(FilaCobro { tipo: 3, cliente: nota.into(), ..Default::default() });
            }
            let mut luego: Vec<PorCobrar> = prestamos
                .iter()
                .filter_map(|p| informes::pendientes(p).into_iter().filter(|c| c.fecha > hoy).min_by_key(|c| c.fecha))
                .collect();
            luego.sort_by(|a, b| (a.fecha, &a.cliente).cmp(&(b.fecha, &b.cliente)));
            if !luego.is_empty() {
                filas.push(FilaCobro { cliente: "Próximos cobros".into(), ..Default::default() });
                filas.extend(luego.iter().take(4).map(|c| fila_cobro(c, hoy)));
            }
        }
        d.set_hoy(modelo(filas));

        let mut filas = vec![];
        for (titulo, lista, tono) in [("Atrasadas", &p.vencidas, 2), ("Hoy", &p.hoy, 0), ("Esta semana", &p.semana, 0)] {
            if !lista.is_empty() {
                filas.push(FilaCobro { cliente: titulo.into(), monto: formatear(suma(lista)).into(), tono, ..Default::default() });
                filas.extend(lista.iter().map(|c| fila_cobro(c, hoy)));
            }
        }
        // De quien no paga esta semana, su siguiente cuota.
        let tope = hoy.mas(7);
        let (libres, luego): (Vec<PorCobrar>, Vec<_>) = proximos.into_iter().filter(|c| c.fecha > tope).partition(|c| c.libre);
        for (titulo, lista) in [("Más adelante", &luego), ("Pagos libres", &libres)] {
            if !lista.is_empty() {
                filas.push(FilaCobro { cliente: titulo.into(), monto: formatear(suma(lista)).into(), ..Default::default() });
                filas.extend(lista.iter().map(|c| fila_cobro(c, hoy)));
            }
        }
        if !filas.is_empty() {
            filas.push(FilaCobro { tipo: 2, ..Default::default() });
        }
        d.set_cobros(modelo(filas));

        // Dinero
        let total = k.total();
        d.set_dinero(Dinero {
            total: formatear(total).into(),
            disponible: formatear(k.disponible).into(),
            calle: formatear(k.prestado).into(),
            ganancia: formatear(k.ganancia).into(),
            p_calle: parte(k.prestado, total),
            p_libre: parte(k.disponible, total),
            p_ganancia: parte(k.ganancia.max(0), total),
            hay_ganancia: k.ganancia > 0,
            vacio: movs.is_empty(),
            nota: if k.sin_anotar > 0 {
                "Toca Meter y anota con cuánto empezaste.".to_owned().into()
            } else {
                "".into()
            },
        });
        d.set_por_reponer(modelo(
            reponer
                .iter()
                .map(|r| FilaMov {
                    id: r.id as i32,
                    detalle: format!("{} {}{}", if r.fecha < hoy { "Era para el" } else { "Para el" }, r.fecha.local(), if r.nota.is_empty() { String::new() } else { format!(" · {}", r.nota) }).into(),
                    monto: formatear(r.falta).into(),
                    tono: if r.fecha < hoy { 2 } else { 0 },
                    ..Default::default()
                })
                .collect(),
        ));
        // Los retiros de ganancia van en otra tabla: aquí llevan id negativo.
        let mut lista: Vec<(Fecha, FilaMov)> = movs
            .iter()
            .map(|m| (m.fecha, m.id, m.monto, &m.nota, nombre_mov(&m.tipo)))
            .chain(retiros.iter().map(|r| (r.fecha, -r.id, -r.monto, &r.nota, "Sacaste ganancia")))
            .map(|(fecha, id, monto, nota, titulo)| (fecha, FilaMov {
                id: id as i32,
                titulo: titulo.into(),
                detalle: if nota.is_empty() { fecha.local().into() } else { format!("{} · {nota}", fecha.local()).into() },
                monto: formatear(monto).into(),
                tono: if monto < 0 { 2 } else { 0 },
            }))
            .collect();
        lista.sort_by_key(|(f, _)| std::cmp::Reverse(*f));
        d.set_movimientos(modelo(lista.into_iter().map(|(_, m)| m).collect()));
        drop(prestamos);
        self.pintar_periodo();
    }

    // ------------------------------------------- ganancias e historial

    fn elegir_periodo(&self, clase: i32) {
        if clase == 3 {
            // Hasta que se acepten los días, sigue marcado lo de antes.
            let (antes, desde, hasta) = self.periodo.get();
            let hoy = self.hoy.get();
            self.ui().global::<Datos>().set_periodo(antes);
            self.confirmar(Pendiente::Rango, "¿Qué días?", "", "Ver", false);
            let ui = self.ui();
            let (desde, hasta) = if antes == 3 { (desde, hasta) } else { (hoy.mas(-6), hoy) };
            ui.set_h_pide_fecha2("Desde".into());
            ui.set_h_fecha2(desde.local().into());
            ui.set_h_pide_fecha("Hasta".into());
            ui.set_h_fecha(hasta.local().into());
            return ui.set_h_mas(true);
        }
        self.periodo.set(periodo_de(clase, self.hoy.get()));
        self.pintar_periodo();
    }

    fn mover_periodo(&self, d: i32) {
        let (clase, desde, hasta) = self.periodo.get();
        // Un día antes del inicio, o uno después del final, ya es el otro.
        let nuevo = periodo_de(clase, if d < 0 { desde.mas(-1) } else { hasta.mas(1) });
        if nuevo.1 <= self.hoy.get() {
            self.periodo.set(nuevo);
            self.pintar_periodo();
        }
    }

    fn pintar_periodo(&self) {
        let (ui, hoy, (clase, desde, hasta)) = (self.ui(), self.hoy.get(), self.periodo.get());
        let d = ui.global::<Datos>();
        let prestamos = self.prestamos.borrow();
        let entradas = informes::entradas(&prestamos);
        let (interes, cobrado) = informes::ganado(&entradas, desde, hasta);
        let tramos: Vec<_> = informes::tramos(desde, hasta).into_iter().map(|(a, b)| (a, b, informes::ganado(&entradas, a, b).0)).collect();
        let escala = tope(tramos.iter().map(|t| t.2).max().unwrap_or(0));
        let (anio, mes, _) = desde.partes();
        let anio_hoy = hoy.partes().0;
        let antes = ["Semana", "Mes", "Año"].get(clase as usize).map(|nombre| {
            let (_, a, b) = periodo_de(clase, desde.mas(-1));
            let anterior = if *nombre == "Semana" { "Semana anterior" } else if *nombre == "Mes" { "Mes anterior" } else { "Año anterior" };
            format!("{anterior}: {}", formatear(informes::ganado(&entradas, a, b).0))
        });
        d.set_periodo(clase);
        d.set_ganado(Ganado {
            titulo: match clase {
                0 => format!("{} al {}", dia_mes(desde), dia_mes(hasta)),
                1 => nombre_mes(anio, mes),
                2 => anio.to_string(),
                _ if desde.partes().0 == anio_hoy && hasta.partes().0 == anio_hoy => format!("{} al {}", dia_mes(desde), dia_mes(hasta)),
                _ => format!("{} al {}", desde.local(), hasta.local()),
            }.into(),
            interes: formatear(interes).into(),
            cobrado: formatear(cobrado).into(),
            capital: formatear(cobrado - interes).into(),
            antes: antes.unwrap_or_default().into(),
            tope: corto(escala).into(),
            medio: corto(escala / 2).into(),
            sigue: hasta < hoy,
        });
        let por_dia = tramos.iter().all(|t| t.0 == t.1);
        let cada = if por_dia && tramos.len() <= 10 { 1 } else if por_dia { 7 } else { tramos.len().div_ceil(12) };
        d.set_barras(modelo(
            tramos
                .iter()
                .enumerate()
                .map(|(i, (a, b, monto))| {
                    let (anio, mes, dia) = a.partes();
                    let nombre = if i % cada != 0 {
                        String::new()
                    } else if !por_dia {
                        nombre_mes(0, mes).to_lowercase().chars().take(3).collect()
                    } else if clase == 0 {
                        a.nombre_dia().into()
                    } else {
                        dia.to_string()
                    };
                    let cuando = if por_dia { a.corta() } else { nombre_mes(anio, mes) };
                    Columna {
                        nombre: nombre.into(),
                        detalle: format!("{cuando}: {}", formatear(*monto)).into(),
                        alto: parte(*monto, escala),
                        marcada: (*a..=*b).contains(&hoy),
                    }
                })
                .collect(),
        ));

        // Historial: lo que entró y salió esos días, lo último primero.
        let filtro = ui.get_filtro_historial();
        let mut lista: Vec<(Fecha, FilaHistorial, i64)> = vec![];
        let mut poner = |tipo: i32, fecha: Fecha, prestamo: i64, titulo: String, detalle: String, monto: i64| {
            if fecha >= desde && fecha <= hasta && (filtro == 0 || filtro == tipo) {
                let signo = if monto < 0 { "−" } else { "+" };
                lista.push((fecha, FilaHistorial {
                    tipo,
                    prestamo: prestamo as i32,
                    titulo: titulo.into(),
                    detalle: detalle.into(),
                    monto: format!("{signo} {}", formatear(monto.abs())).into(),
                    entra: monto >= 0,
                }, monto));
            }
        };
        let b = self.base.borrow();
        for p in prestamos.iter() {
            let interes = if p.interes_total > 0 { format!(" · ganarás {}", formatear(p.interes_total)) } else { String::new() };
            poner(2, p.creado, p.id, p.cliente.clone(), format!("Le prestaste{interes}"), -p.monto);
        }
        for m in b.movimientos().unwrap_or_default() {
            poner(3, m.fecha, 0, nombre_mov(&m.tipo).into(), m.nota, m.monto);
        }
        for r in b.retiros_de_ganancia().unwrap_or_default() {
            poner(3, r.fecha, 0, "Sacaste ganancia".into(), r.nota, -r.monto);
        }
        for e in entradas {
            let detalle = if e.interes > 0 {
                format!("Capital {} · interés {}", sin_simbolo(e.monto - e.interes), sin_simbolo(e.interes))
            } else {
                "Te pagó".into()
            };
            poner(1, e.fecha, e.prestamo, e.cliente, detalle, e.monto);
        }
        lista.sort_by_key(|(f, _, _)| std::cmp::Reverse(*f));
        let mut filas: Vec<FilaHistorial> = vec![];
        for grupo in lista.chunk_by(|a, b| a.0 == b.0) {
            let dia = grupo[0].0;
            let entro: i64 = grupo.iter().filter(|g| g.1.tipo == 1).map(|g| g.2).sum();
            filas.push(FilaHistorial {
                titulo: if dia == hoy { "Hoy".into() } else if dia == hoy.mas(-1) { "Ayer".into() } else { dia.corta().into() },
                monto: if entro > 0 { format!("Cobraste {}", formatear(entro)).into() } else { "".into() },
                ..Default::default()
            });
            filas.extend(grupo.iter().map(|g| g.1.clone()));
        }
        if !filas.is_empty() {
            filas.push(FilaHistorial { tipo: 4, ..Default::default() });
        }
        d.set_historial(modelo(filas));
    }

    fn mover_mes(&self, d: i32) {
        let (a, m) = self.mes.get();
        let n = a * 12 + m as i32 - 1 + d;
        let (a, m) = (n.div_euclid(12), n.rem_euclid(12) as u32 + 1);
        self.mes.set((a, m));
        let (ha, hm, hd) = self.hoy.get().partes();
        self.ui().global::<Datos>().set_dia_elegido(if (ha, hm) == (a, m) { hd as i32 } else { 1 });
        self.pintar_calendario();
    }

    fn pintar_calendario(&self) {
        let (ui, hoy, (a, m)) = (self.ui(), self.hoy.get(), self.mes.get());
        let d = ui.global::<Datos>();
        let prestamos = self.prestamos.borrow();
        let montos = informes::calendario(&prestamos, a, m);
        let primero = Fecha::de(a, m, 1);
        d.set_mes(nombre_mes(a, m).into());
        d.set_mes_total(format!("Por cobrar: {}", formatear(montos.iter().sum())).into());
        d.set_mes_hueco(primero.dia_semana() as i32);
        d.set_dias(modelo(
            montos
                .iter()
                .enumerate()
                .map(|(i, monto)| Dia {
                    numero: i as i32 + 1,
                    monto: if *monto > 0 { corto(*monto).into() } else { "".into() },
                    hoy: primero.mas(i as i32) == hoy,
                })
                .collect(),
        ));
        let dia = primero.mas(d.get_dia_elegido() - 1);
        let lista: Vec<PorCobrar> = prestamos.iter().flat_map(informes::pendientes).filter(|c| c.fecha == dia).collect();
        d.set_dia_titulo(if lista.is_empty() {
            format!("{}: nada por cobrar", dia.corta()).into()
        } else {
            format!("{}: {}", dia.corta(), formatear(suma(&lista))).into()
        });
        d.set_del_dia(modelo(lista.iter().map(|c| fila_cobro(c, hoy)).collect()));
    }

    fn pintar_prestamos(&self) {
        let ui = self.ui();
        let (busca, filtro) = (simple(ui.get_buscar_prestamo().trim()), ui.get_filtro_prestamo());
        let prestamos = self.prestamos.borrow();
        let mut lista: Vec<&Prestamo> = prestamos
            .iter()
            .filter(|p| match filtro {
                0 => p.estado == Estado::Activo,
                1 => p.estado == Estado::Activo && p.resumen.vencidas > 0,
                2 => p.estado == Estado::Terminado,
                _ => true,
            })
            .filter(|p| busca.is_empty() || simple(&p.cliente).contains(&busca))
            .collect();
        // Primero los que más días llevan atrasados.
        lista.sort_by_key(|p| std::cmp::Reverse(if p.estado == Estado::Activo { p.resumen.atraso } else { -1 }));
        let mut filas: Vec<FilaPrestamo> = lista.into_iter().map(fila_prestamo).collect();
        if !filas.is_empty() {
            filas.push(FilaPrestamo::default());
        }
        ui.global::<Datos>().set_prestamos(modelo(filas));
    }

    fn fila_cliente(&self, c: &Cliente) -> FilaCliente {
        let prestamos = self.prestamos.borrow();
        let suyos = || prestamos.iter().filter(|p| p.cliente_id == c.id && p.estado == Estado::Activo);
        let debe: i64 = suyos().map(|p| p.resumen.pendiente).sum();
        let atraso = suyos().map(|p| p.resumen.atraso).max().unwrap_or(0);
        FilaCliente {
            id: c.id as i32,
            nombre: c.nombre.as_str().into(),
            iniciales: iniciales(&c.nombre).into(),
            detalle: if atraso > 0 {
                format!("{} · {}", formatear(debe), plural(atraso.into(), "día tarde", "días tarde")).into()
            } else if debe > 0 {
                formatear(debe).into()
            } else {
                "No debe nada".into()
            },
            monto: if debe > 0 { formatear(debe).into() } else { "".into() },
            tono: if atraso > 0 { 2 } else { 0 },
        }
    }

    fn encontrar(&self, busca: &str) -> Vec<Cliente> {
        let busca = simple(busca.trim());
        self.clientes
            .borrow()
            .iter()
            .filter(|c| busca.is_empty() || simple(&c.nombre).contains(&busca) || c.telefono.contains(&busca) || c.dni.contains(&busca))
            .cloned()
            .collect()
    }

    fn pintar_clientes(&self) {
        let ui = self.ui();
        // Quien aún debe, quien ya terminó y quien nunca tuvo préstamos.
        let mut grupos = [("Con préstamo activo", vec![]), ("Culminados", vec![]), ("Sin préstamos", vec![])];
        for c in self.encontrar(&ui.get_buscar_cliente()) {
            let prestamos = self.prestamos.borrow();
            let mut suyos = prestamos.iter().filter(|p| p.cliente_id == c.id).peekable();
            let grupo = if suyos.peek().is_none() { 2 } else if suyos.any(|p| p.estado == Estado::Activo) { 0 } else { 1 };
            grupos[grupo].1.push(self.fila_cliente(&c));
        }
        let mut filas = vec![];
        for (titulo, lista) in grupos {
            if !lista.is_empty() {
                filas.push(FilaCliente { nombre: titulo.into(), monto: lista.len().to_string().into(), ..Default::default() });
                filas.extend(lista);
            }
        }
        if !filas.is_empty() {
            filas.push(FilaCliente::default());
        }
        ui.global::<Datos>().set_clientes(modelo(filas));
    }

    fn pintar_prestamo(&self) {
        let Some(p) = self.actual() else { return };
        let (ui, hoy, r) = (self.ui(), self.hoy.get(), &p.resumen);
        let d = ui.global::<Datos>();
        let (etiqueta, tono) = etiqueta(&p);
        d.set_prestamo(VerPrestamo {
            id: p.id as i32,
            cliente: p.cliente.as_str().into(),
            falta: formatear(if p.estado == Estado::Refinanciado { 0 } else { r.pendiente }).into(),
            avance: parte(p.total - r.pendiente, p.total),
            avance_texto: if p.libre {
                format!("Pagó {} de {}", formatear(p.total - r.pendiente), formatear(p.total)).into()
            } else {
                format!("{} de {} cuotas", r.pagadas, r.cuotas).into()
            },
            etiqueta: etiqueta.into(),
            tono,
            prestado: sin_simbolo(p.monto).into(),
            total: sin_simbolo(p.total).into(),
            interes: sin_simbolo(p.interes_total).into(),
            pagado: sin_simbolo(p.total - r.pendiente).into(),
            pagado_capital: sin_simbolo(r.capital_recuperado).into(),
            pagado_interes: sin_simbolo(r.interes_cobrado).into(),
            falta_total: sin_simbolo(r.pendiente).into(),
            falta_capital: sin_simbolo(r.capital_pendiente).into(),
            falta_interes: sin_simbolo(r.interes_por_cobrar).into(),
            tasa: if p.interes_total == 0 { "Sin interés".into() } else { porcentaje(p.tasa).into() },
            libre: p.libre,
            pagadas: r.pagadas as i32,
            cuota: formatear(p.cuota).into(),
            plazo: if p.libre { format!("Pagos libres, {}", p.inicio.local()).into() } else { format!("{} · {}", plural(r.cuotas, "cuota", "cuotas"), p.frecuencia.nombre().to_lowercase()).into() },
            notas: p.notas.trim_matches([' ', '|']).into(),
            abierto: p.estado != Estado::Refinanciado,
            sin_cobros: r.pagadas == 0 && p.abonos.is_empty(),
            siguiente: informes::pendientes(&p).iter().min_by_key(|c| c.fecha).map_or(0, |c| c.numero as i32),
        });
        let reparto = nucleo::calculo::repartir_abonos(&p.cuotas, &p.abonos_simples());
        d.set_cuotas(modelo(
            p.cuotas
                .iter()
                .zip(reparto)
                .map(|(c, a)| {
                    let atrasada = !c.pagada && c.fecha < hoy;
                    let detalle = if c.pagada {
                        let cuando = c.fecha_pago.map_or(String::new(), |f| format!(" el {}", f.local()));
                        let base = if c.abono_usado >= c.monto { format!("Cubierta con abono{cuando}") } else { format!("Pagada{cuando}") };
                        if c.al_capital { format!("{base} · a capital") } else { base }
                    } else if a.abono > 0 {
                        format!("Ya dio {} de {}", formatear(a.abono), formatear(c.monto))
                    } else if let Some(f) = c.fecha_original {
                        format!("Aplazada: era para el {}", f.local())
                    } else {
                        c.fecha.vencimiento(hoy)
                    };
                    FilaCuota {
                        numero: c.numero as i32,
                        fecha: format!("{} {}", c.fecha.nombre_dia(), c.fecha.local()).into(),
                        detalle: detalle.into(),
                        monto: formatear(if c.pagada { c.monto } else { a.a_cobrar }).into(),
                        estado: if c.pagada { 1 } else if atrasada { 2 } else { 0 },
                    }
                })
                .collect(),
        ));
        d.set_abonos(modelo(
            informes::pagos_con_saldo(&p)
                .into_iter()
                .rev()
                .map(|(a, quedo)| FilaMov {
                    id: a.id as i32,
                    titulo: a.fecha.local().into(),
                    detalle: match (p.libre, a.nota.as_str()) {
                        (true, "") => format!("Quedó en {}", formatear(quedo)).into(),
                        (true, nota) => format!("Quedó en {} · {nota}", formatear(quedo)).into(),
                        (false, nota) => nota.into(),
                    },
                    monto: formatear(a.monto).into(),
                    tono: 0,
                })
                .collect(),
        ));
    }

    fn pintar_cliente(&self) {
        let id = self.cliente.get();
        let Some(c) = self.clientes.borrow().iter().find(|c| c.id == id).cloned() else { return };
        let ui = self.ui();
        let d = ui.global::<Datos>();
        let prestamos = self.prestamos.borrow();
        let suyos: Vec<&Prestamo> = prestamos.iter().filter(|p| p.cliente_id == id).collect();
        let debe: i64 = suyos.iter().filter(|p| p.estado == Estado::Activo).map(|p| p.resumen.pendiente).sum();
        let (texto, tono) = match informes::puntualidad(suyos.iter().copied(), self.hoy.get()) {
            None => ("Cliente nuevo".to_owned(), 0),
            Some(n) => (format!("Puntual {n}%"), if n >= 80 { 1 } else if n < 50 { 2 } else { 0 }),
        };
        d.set_cliente(VerCliente {
            id: id as i32,
            nombre: c.nombre.into(),
            telefono: c.telefono.into(),
            dni: c.dni.into(),
            ubicacion: c.ubicacion.into(),
            notas: c.notas.into(),
            debe: formatear(debe).into(),
            puntualidad: texto.into(),
            tono,
            sin_prestamos: suyos.is_empty(),
            prestado: formatear(suyos.iter().map(|p| p.monto).sum()).into(),
            ganado: formatear(suyos.iter().map(|p| p.resumen.interes_cobrado).sum()).into(),
        });
        let hoy = self.hoy.get();
        let toca = suyos.iter().filter_map(|p| informes::pendientes(p).into_iter().min_by_key(|c| c.fecha));
        d.set_cobros_cliente(modelo(toca.map(|c| FilaCobro { iniciales: c.numero.to_string().into(), cliente: cuando(&c, hoy).into(), detalle: if c.libre { "Anota lo que te dé".into() } else { format!("Cuota {} de {}", c.numero, c.de).into() }, ..fila_cobro(&c, hoy) }).collect()));
        let (activos, hechos): (Vec<&Prestamo>, Vec<_>) = suyos.into_iter().partition(|p| p.estado == Estado::Activo);
        let fila = |p: &Prestamo| FilaPrestamo { cliente: format!("Diste {}", formatear(p.monto).trim_end_matches(".00")).into(), ..fila_prestamo(p) };
        d.set_del_cliente(modelo(activos.into_iter().map(fila).collect()));
        d.set_culminados(modelo(
            hechos
                .into_iter()
                .map(|p| {
                    let fin = p.cuotas.iter().filter_map(|c| c.fecha_pago).chain(p.abonos.iter().map(|a| a.fecha)).max();
                    FilaPrestamo {
                        detalle: match fin {
                            Some(fin) => format!("{} al {}", p.creado.local(), fin.local()).into(),
                            None => p.creado.local().into(),
                        },
                        de_total: if p.resumen.interes_cobrado > 0 { format!("Ganaste {}", sin_simbolo(p.resumen.interes_cobrado)).into() } else { "Sin interés".into() },
                        ..fila(p)
                    }
                })
                .collect(),
        ));
    }

    // ------------------------------------------------------------- cobros

    /// Guarda un cambio en un préstamo y ofrece deshacerlo.
    fn cambiar_prestamo(&self, id: i64, hacer: impl FnOnce(&Base) -> Res<String>) -> Res<()> {
        let (antes, texto) = {
            let b = self.base.borrow();
            (b.prestamo(id, self.hoy.get())?, hacer(&b)?)
        };
        plataforma::vibrar();
        let cobro = self.base.borrow().prestamo(id, self.hoy.get()).is_ok_and(|p| p.resumen.pendiente < antes.resumen.pendiente);
        self.sonar(if cobro { "cobro" } else { "listo" });
        self.refrescar();
        self.avisar_deshacer(&texto, Reversible::Prestamo(Box::new(antes)));
        Ok(())
    }

    fn deshacer(&self) {
        let anterior = self.reversible.take();
        let r = match anterior {
            None => return,
            Some(Reversible::Prestamo(p)) => {
                let r = self.base.borrow().restaurar_prestamo(&p);
                r.map(|()| "Deshecho")
            }
            Some(Reversible::Importacion) => {
                let anterior = self.carpeta.join("anterior.db");
                let r = self.base.borrow_mut().importar(&anterior, &self.carpeta.join("descartado.db"));
                r.map(|_| "Tus datos anteriores están de vuelta")
            }
        };
        self.terminar(r);
    }

    /// Repinta y cuenta cómo fue.
    fn terminar(&self, r: Res<&str>) {
        match r {
            Ok(t) => {
                self.refrescar();
                self.avisar(t);
            }
            Err(e) => self.avisar(&e),
        }
    }

    fn enviar(&self, telefono: &str, mensaje: &str) {
        match informes::enlace_whatsapp(telefono, mensaje) {
            Some(url) => plataforma::abrir_enlace(&url),
            None => plataforma::compartir(mensaje),
        }
    }

    fn recordar(&self, id: i64, numero: i64) {
        if let Some(c) = self.por_cobrar(id, numero) {
            let r = &informes::recados(&[c])[0];
            if informes::enlace_whatsapp(&r.primero.telefono, "").is_some() {
                self.anotar_avisado(r.primero.cliente_id);
            }
            self.enviar(&r.primero.telefono, &self.redactar(r));
        }
    }

    // -------------------------------------------------- recordar a clientes

    fn mensaje(&self) -> String {
        self.base.borrow().ajuste("mensajeCobro").filter(|m| !m.trim().is_empty()).unwrap_or_else(|| informes::mensaje_base(&self.negocio()))
    }

    fn redactar(&self, r: &informes::Recado) -> String {
        informes::redactar(&self.mensaje(), r, self.hoy.get())
    }

    fn leer_mensaje(&self) {
        self.ui().set_a_mensaje(self.mensaje().into());
    }

    fn guardar_mensaje(&self) {
        let escrito: String = self.ui().get_a_mensaje().trim().chars().take(1500).collect();
        // El original no se guarda: así sigue al nombre del negocio si cambia.
        let propio = escrito != informes::mensaje_base(&self.negocio());
        self.ajustar("mensajeCobro", if propio { &escrito } else { "" });
        self.pintar_avisar();
        self.programar_nube(4);
    }

    /// A quiénes toca escribirles: 0 los de hoy, 1 los de mañana, 2 los atrasados.
    fn recados(&self, grupo: i32) -> Vec<informes::Recado> {
        let hoy = self.hoy.get();
        let p = informes::panel(&self.prestamos.borrow(), hoy);
        informes::recados(&match grupo {
            0 => p.hoy,
            1 => p.semana.into_iter().filter(|c| c.fecha == hoy.mas(1)).collect(),
            _ => p.vencidas,
        })
    }

    fn abrir_avisar(&self) {
        let ui = self.ui();
        let grupo = [0, 2, 1].into_iter().find(|g| !self.recados(*g).is_empty()).unwrap_or(0);
        ui.global::<Datos>().set_avisar_grupo(grupo);
        ui.set_ver_mensaje(false);
        self.leer_mensaje();
        self.parar_turno();
        self.pintar_avisar();
        ui.set_abierto_avisar(true);
    }

    /// Los de la lista que tienen teléfono y a los que hoy no se les escribió.
    fn por_avisar(&self) -> Vec<informes::Recado> {
        let ya = avisados(&self.carpeta, self.hoy.get());
        let mut lista = self.recados(self.ui().global::<Datos>().get_avisar_grupo());
        lista.retain(|r| !ya.contains(&r.primero.cliente_id) && informes::enlace_whatsapp(&r.primero.telefono, "").is_some());
        lista
    }

    fn pintar_avisar(&self) {
        let (ui, hoy) = (self.ui(), self.hoy.get());
        let d = ui.global::<Datos>();
        let ya = avisados(&self.carpeta, hoy);
        let lista = self.recados(d.get_avisar_grupo());
        let ejemplo = lista.first().map_or_else(
            || {
                let c = PorCobrar {
                    prestamo: 0, cliente_id: 0, numero: 3, de: 8, fecha: hoy, monto: 5_000, interes: 0, dado: 0,
                    aplazada: false, libre: false, cliente: "Rosa".into(), telefono: String::new(),
                };
                self.redactar(&informes::recados(&[c])[0])
            },
            |r| self.redactar(r),
        );
        d.set_avisar_ejemplo(ejemplo.into());
        d.set_mensaje_propio(self.base.borrow().ajuste("mensajeCobro").is_some_and(|m| !m.trim().is_empty()));
        d.set_avisar_faltan(self.por_avisar().len() as i32);
        d.set_avisar(modelo(
            lista
                .iter()
                .map(|r| {
                    let c = &r.primero;
                    let que = if r.cuotas > 1 { format!("{} cuotas", r.cuotas) } else if c.libre { "Pagos libres".into() } else { format!("Cuota {}/{}", c.numero, c.de) };
                    FilaAviso {
                        cliente: c.cliente_id as i32,
                        nombre: c.cliente.as_str().into(),
                        iniciales: iniciales(&c.cliente).into(),
                        detalle: format!("{} · {que}", formatear(r.monto)).into(),
                        estado: if informes::enlace_whatsapp(&c.telefono, "").is_none() { 2 } else { i32::from(ya.contains(&c.cliente_id)) },
                    }
                })
                .collect(),
        ));
    }

    fn anotar_avisado(&self, cliente: i64) {
        let hoy = self.hoy.get();
        let mut ya = avisados(&self.carpeta, hoy);
        ya.insert(cliente);
        let ids: Vec<String> = ya.iter().map(i64::to_string).collect();
        let _ = std::fs::write(self.carpeta.join(AVISADOS), format!("{}\n{}", hoy.iso(), ids.join("\n")));
    }

    /// Abre el chat de un cliente de la lista, o su ficha si no tiene teléfono.
    fn avisar_a(&self, id: i64) {
        let lista = self.recados(self.ui().global::<Datos>().get_avisar_grupo());
        let Some(r) = lista.iter().find(|r| r.primero.cliente_id == id) else { return };
        if informes::enlace_whatsapp(&r.primero.telefono, "").is_none() {
            let cliente = self.clientes.borrow().iter().find(|c| c.id == id).cloned();
            if let Some(c) = cliente {
                self.formulario_cliente(&c);
            }
            return;
        }
        self.anotar_avisado(id);
        self.enviar(&r.primero.telefono, &self.redactar(r));
        self.pintar_avisar();
    }

    /// WhatsApp no deja que otra app envíe por su cuenta: se abre un chat, la
    /// persona toca enviar y, al volver, se abre el que sigue.
    fn avisar_siguiente(&self) {
        self.parar_turno();
        if let Some(r) = self.por_avisar().first() {
            self.turno.set(Some(std::time::Instant::now()));
            self.avisar_a(r.primero.cliente_id);
        }
    }

    fn parar_turno(&self) {
        self.turno.set(None);
        self.reloj_turno.stop();
        self.ui().global::<Datos>().set_avisar_sigue("".into());
    }

    fn seguir_turno(&self) {
        let Some(salio) = self.turno.take() else { return };
        if salio.elapsed().as_secs() > TURNO || !self.ui().get_abierto_avisar() {
            return;
        }
        let Some(r) = self.por_avisar().into_iter().next() else {
            return self.avisar("Listo, no queda nadie por avisar");
        };
        self.ui().global::<Datos>().set_avisar_sigue(r.primero.cliente.into());
        // Un momento para poder parar.
        self.reloj_turno.start(slint::TimerMode::SingleShot, std::time::Duration::from_millis(1800), || {
            if let Some(c) = CONTROL.with_borrow(Clone::clone) {
                c.avisar_siguiente();
            }
        });
    }

    fn escribir_cliente(&self) {
        let d = self.ui().global::<Datos>().get_cliente();
        self.enviar(&d.telefono, &format!("Hola {}.", d.nombre));
    }

    // -------------------------------------------------------------- hoja

    fn confirmar(&self, que: Pendiente, titulo: &str, texto: &str, boton: &str, peligro: bool) {
        self.pendiente.replace(Some(que));
        let ui = self.ui();
        ui.set_h_titulo(titulo.into());
        ui.set_h_texto(texto.into());
        ui.set_h_boton(boton.into());
        ui.set_h_peligro(peligro);
        ui.set_h_error("".into());
        ui.set_h_formas(modelo(vec![]));
        ui.set_h_forma(0);
        for vaciar in [
            App::set_h_pide_monto, App::set_h_pide_fecha, App::set_h_pide_fecha2, App::set_h_pide_recargo, App::set_h_pide_nota,
            App::set_h_opcion, App::set_h_opcion_detalle, App::set_h_resumen, App::set_h_monto, App::set_h_recargo, App::set_h_nota,
        ] {
            vaciar(&ui, "".into());
        }
        ui.set_h_opcion_puesta(false);
        ui.set_h_enlaces(false);
        ui.set_h_mas(false);
        ui.set_h_hay_mas(false);
        ui.set_h_fecha(self.hoy.get().local().into());
        ui.set_h_fecha2(self.hoy.get().mas(7).local().into());
        ui.invoke_callar();
        ui.set_hoja(true);
    }

    fn pedir(&self, monto: &str, sugerido: &str, fecha: &str, nota: &str) {
        let ui = self.ui();
        ui.set_h_pide_monto(monto.into());
        ui.set_h_monto(sugerido.into());
        ui.set_h_pide_fecha(fecha.into());
        ui.set_h_pide_nota(nota.into());
        ui.set_h_hay_mas(true);
        self.calcular_hoja();
    }

    fn opcion(&self, nombre: &str, detalle: &str) {
        self.ui().set_h_opcion(nombre.into());
        self.ui().set_h_opcion_detalle(detalle.into());
    }

    fn pedir_abono(&self) {
        if let Some(p) = self.actual() {
            let fuera = !self.ui().get_abierto_prestamo();
            self.confirmar(Pendiente::Abonar, &p.cliente, &format!("Debe {}", formatear(p.resumen.pendiente)), "Guardar pago", false);
            self.ui().set_h_enlaces(fuera);
            self.pedir("¿Cuánto te dio?", "", "Fecha", "Nota");
        }
    }

    fn por_cobrar(&self, id: i64, numero: i64) -> Option<PorCobrar> {
        let lista = self.prestamos.borrow();
        lista.iter().find(|p| p.id == id).and_then(|p| informes::pendientes(p).into_iter().find(|c| c.numero == numero))
    }

    fn pedir_cobro(&self, id: i64, numero: i64) {
        let Some(c) = self.por_cobrar(id, numero) else { return };
        if c.libre {
            self.prestamo.set(id);
            self.pintar_prestamo();
            return self.pedir_abono();
        }
        let texto = format!("Cuota {numero} de {} · {}", c.de, cuando(&c, self.hoy.get()));
        self.confirmar(Pendiente::Cobrar(id, numero), &c.cliente, &texto, "", false);
        let ui = self.ui();
        let al_capital = self.prestamos.borrow().iter().find(|p| p.id == id)
            .and_then(|p| p.cuotas.iter().find(|c| c.numero == numero)).is_some_and(|c| c.al_capital);
        ui.set_h_opcion_puesta(al_capital);
        ui.set_h_enlaces(!ui.get_abierto_prestamo());
        ui.set_h_hay_mas(true);
        ui.set_h_formas(modelo(vec!["Todo".into(), "Una parte".into(), "Aplazar".into()]));
        self.calcular_hoja();
    }

    /// Ajusta los campos y el resumen a lo que se va escribiendo.
    fn calcular_hoja(&self) {
        let ui = self.ui();
        ui.set_h_error("".into());
        let Some(que) = self.pendiente.borrow().clone() else { return };
        let monto = leer_centimos(&ui.get_h_monto()).unwrap_or(0);
        match que {
            Pendiente::Cobrar(id, n) => {
                let Some(c) = self.por_cobrar(id, n) else { return };
                let forma = ui.get_h_forma();
                let si = |ver: bool, t: &str| if ver { t.into() } else { SharedString::new() };
                ui.set_h_pide_monto(si(forma == 1, "¿Cuánto te dio?"));
                ui.set_h_pide_fecha(si(forma != 2, "Fecha del pago"));
                ui.set_h_pide_fecha2(match forma {
                    1 => "¿Cuándo paga el resto?".into(),
                    2 => "Nueva fecha de la cuota".into(),
                    _ => "".into(),
                });
                ui.set_h_pide_recargo(si(forma == 2, "Recargo por atraso"));
                // El interruptor cambia de sentido al aplazar: no se arrastra.
                let nombre: SharedString = if forma == 2 { "Mover las siguientes" } else { "Interés a mi capital" }.into();
                if ui.get_h_opcion() != nombre && !ui.get_h_opcion().is_empty() {
                    ui.set_h_opcion_puesta(false);
                }
                ui.set_h_opcion(nombre);
                                let destino = |interes: i64, capital: i64| {
                    if ui.get_h_opcion_puesta() {
                        format!("Capital +{}", formatear(capital + interes))
                    } else {
                        format!("Capital {} · Ganancia {}", formatear(capital), formatear(interes))
                    }
                };
                let (boton, resumen) = match forma {
                    0 => (format!("Cobrar {}", formatear(c.monto)), destino(c.interes, c.monto - c.interes)),
                    1 if monto <= 0 => ("Guardar pago".into(), format!("Debe {} de esta cuota.", formatear(c.monto))),
                    1 if monto >= c.monto => ("Guardar pago".into(), format!("Eso cubre toda la cuota ({}). Elige \"Todo\".", formatear(c.monto))),
                    1 => {
                        let interes = (c.interes as f64 * monto as f64 / c.monto as f64).round() as i64;
                        (format!("Cobrar {}", formatear(monto)), format!("Queda debiendo {}\n{}", formatear(c.monto - monto), destino(interes, monto - interes)))
                    }
                    _ => {
                        let recargo = leer_centimos(&ui.get_h_recargo()).unwrap_or(0).max(0);
                        ("Aplazar".into(), format!("Pagará {} el {}", formatear(c.monto + recargo), ui.get_h_fecha2()))
                    }
                };
                ui.set_h_boton(boton.into());
                ui.set_h_resumen(resumen.into());
            }
            Pendiente::Sacar => {
                let k = self.dinero.get();
                ui.set_h_pide_fecha2(if ui.get_h_opcion_puesta() { "¿Cuándo lo repones?".into() } else { "".into() });
                ui.set_h_resumen(if monto > 0 && monto <= k.disponible {
                    format!("Te quedan {}", formatear(k.disponible - monto)).into()
                } else {
                    "".into()
                });
            }
            Pendiente::Abonar => {
                let falta = self.actual().map_or(0, |p| p.resumen.pendiente);
                ui.set_h_resumen(if monto > 0 && monto <= falta { format!("Queda debiendo {}", formatear(falta - monto)).into() } else { "".into() });
            }
            Pendiente::Meter if monto > 0 => {
                let k = self.dinero.get();
                ui.set_h_resumen(format!("Tendrás {}", formatear((k.capital + monto - k.prestado).max(0))).into());
            }
            _ => {}
        }
    }

    fn tocar_cuota(&self, numero: i64) {
        let Some(p) = self.actual() else { return };
        let Some(c) = p.cuotas.iter().find(|c| c.numero == numero) else { return };
        if !c.pagada {
            return self.pedir_cobro(p.id, numero);
        }
        if c.abono_usado >= c.monto {
            return self.avisar("La cubrió un abono. Para cambiarla, borra ese abono más abajo.");
        }
        self.confirmar(Pendiente::Deshacer(numero), &format!("¿Deshacer el cobro de la cuota {numero}?"),
            "Volverá a quedar pendiente.", "Deshacer", true);
    }

    fn aceptar(&self) {
        let Some(que) = self.pendiente.borrow().clone() else { return };
        let ui = self.ui();
        let r = self.hacer(&que);
        match r {
            Err(e) => ui.set_h_error(e.into()),
            Ok(texto) => {
                ui.invoke_volver();
                match que {
                    Pendiente::BorrarPrestamo => ui.set_abierto_prestamo(false),
                    Pendiente::BorrarCliente => ui.set_abierto_cliente(false),
                    _ => {}
                }
                // Sin texto: la acción ya repintó y avisó por su cuenta.
                if !texto.is_empty() {
                    self.sonar("listo");
                    self.terminar(Ok(texto));
                }
            }
        }
    }

    fn hacer(&self, que: &Pendiente) -> Res<&'static str> {
        let ui = self.ui();
        let hoy = self.hoy.get();
        let leer_fecha = |t: SharedString| Fecha::leer_local(&t).ok_or("Escribe la fecha así: 25/12/2026.");
        let monto = if ui.get_h_pide_monto().is_empty() {
            0
        } else {
            leer_centimos(&ui.get_h_monto()).filter(|m| *m > 0).ok_or("Escribe un monto mayor a S/ 0.00.")?
        };
        let fecha = if ui.get_h_pide_fecha().is_empty() { hoy } else { leer_fecha(ui.get_h_fecha())? };
        if fecha > hoy {
            return Err("La fecha no puede ser futura.".into());
        }
        let fecha2 = if ui.get_h_pide_fecha2().is_empty() { None } else { Some(leer_fecha(ui.get_h_fecha2())?) };
        let (nota, opcion) = (ui.get_h_nota(), ui.get_h_opcion_puesta());
        let id = self.prestamo.get();
        match que {
            Pendiente::Cobrar(id, n) => {
                let quien = self.por_cobrar(*id, *n).ok_or("Esa cuota ya no está pendiente.")?.cliente;
                let quien = quien.split_whitespace().next().unwrap_or_default();
                match (ui.get_h_forma(), fecha2) {
                    (1, Some(resto)) => self.cambiar_prestamo(*id, |b| {
                        let falta = b.cobrar_parte(*id, *n, monto, fecha, resto, opcion)?;
                        Ok(format!("Cobraste {} · debe {}", formatear(monto), formatear(falta)))
                    })?,
                    (2, Some(nueva)) => {
                        let t = ui.get_h_recargo();
                        let recargo = if t.trim().is_empty() { 0 } else { leer_centimos(&t).ok_or("Revisa el recargo.")? };
                        self.cambiar_prestamo(*id, |b| {
                            b.aplazar(*id, *n, nueva, opcion, recargo)?;
                            Ok(format!("Aplazada al {}", nueva.local()))
                        })?;
                    }
                    _ => self.cambiar_prestamo(*id, |b| {
                        let c = b.cobrar(*id, *n, fecha, opcion)?;
                        let extra = if c.terminado { ". ¡Préstamo terminado!" } else { "" };
                        Ok(format!("Cobraste {} · {quien}{extra}", formatear(c.efectivo)))
                    })?,
                }
                return Ok("");
            }
            Pendiente::Abonar => {
                self.cambiar_prestamo(id, |b| b.abonar(id, monto, fecha, &nota).map(|_| format!("Anotado: {}", formatear(monto))))?;
                return Ok("");
            }
            Pendiente::Importar(ruta) => {
                self.importar(ruta)?;
                return Ok("");
            }
            Pendiente::Nube(copia) if ui.get_h_forma() == 0 => {
                self.traer(copia)?;
                return Ok("Listo: tus datos de la nube");
            }
            Pendiente::Nube(copia) => {
                // Se acepta la versión vista y se guarda encima lo de aquí.
                // Al terminar se repinta, y eso programa el envío.
                self.anotar_nube(None, copia.revision.clone());
                self.sin_elegir.set(false);
                return Ok("Se guardará lo de este celular");
            }
            Pendiente::SinCuenta => {
                self.ajustar("sin-cuenta", "1");
                ui.set_bienvenida(false);
                self.dar_guia();
                return Ok("");
            }
            Pendiente::Rango => {
                let desde = fecha2.ok_or("Escribe desde qué día.")?;
                if desde > fecha {
                    return Err("\"Desde\" debe ir antes que \"Hasta\".".into());
                }
                self.periodo.set((3, desde, fecha));
                self.pintar_periodo();
                return Ok("");
            }
            Pendiente::Salir => {
                self.cerrar_cuenta();
                return Ok("Saliste de tu cuenta");
            }
            _ => {}
        }
        let b = self.base.borrow();
        match que {
            Pendiente::Meter => b.agregar_capital(monto, fecha, &nota).map(|()| "Capital agregado"),
            Pendiente::Sacar => b.sacar_capital(monto, fecha, &nota, fecha2).map(|()| "Retiro guardado"),
            Pendiente::Reponer(r) => b.reponer_capital(*r, monto, fecha).map(|()| "Capital repuesto"),
            Pendiente::GananciaACapital => b.ganancia_a_capital(monto, fecha, "").map(|()| "Ya es parte de tu capital"),
            Pendiente::SacarGanancia => b.sacar_ganancia(monto, fecha, &nota).map(|()| "Retiro guardado"),
            Pendiente::Deshacer(n) => b.deshacer_cobro(id, *n).map(|()| "La cuota volvió a quedar pendiente"),
            Pendiente::BorrarPrestamo => b.borrar_prestamo(id).map(|()| "Préstamo borrado"),
            Pendiente::BorrarAbono(a) => b.borrar_abono(id, *a).map(|()| "Abono borrado"),
            Pendiente::BorrarMovimiento(m) if *m < 0 => b.borrar_retiro_de_ganancia(-m).map(|()| "Movimiento borrado"),
            Pendiente::BorrarMovimiento(m) => b.borrar_movimiento(*m).map(|()| "Movimiento borrado"),
            Pendiente::BorrarCliente => b.borrar_cliente(self.cliente.get()).map(|()| "Cliente borrado"),
            Pendiente::Cobrar(..) | Pendiente::Abonar | Pendiente::Importar(_) | Pendiente::Nube(_) | Pendiente::Salir | Pendiente::Rango | Pendiente::SinCuenta => Ok(""),
        }
    }

    // -------------------------------------------------------- formularios

    fn abrir_prestamo(&self, id: i64) {
        self.prestamo.set(id);
        self.pintar_prestamo();
        self.ui().set_ver_detalles(false);
        self.ui().set_ver_pagadas(false);
        self.ui().set_abierto_prestamo(true);
    }

    fn abrir_cliente(&self, id: i64) {
        self.cliente.set(id);
        self.pintar_cliente();
        self.ui().set_abierto_cliente(true);
    }

    fn sugerir(&self, texto: &str) {
        let lista = if texto.trim().is_empty() { vec![] } else { self.encontrar(texto) };
        let filas = lista.iter().take(4).map(|c| self.fila_cliente(c)).collect();
        self.ui().global::<Datos>().set_sugeridos(modelo(filas));
    }

    fn nuevo_prestamo(&self, cliente: i64) {
        let ui = self.ui();
        let nombre = self.clientes.borrow().iter().find(|c| c.id == cliente).map_or(String::new(), |c| c.nombre.clone());
        ui.set_f_modo(0);
        ui.set_f_cliente(cliente as i32);
        ui.set_f_nombre(nombre.into());
        ui.set_f_monto("".into());
        ui.set_f_cuotas("4".into());
        ui.set_f_frecuencia(1);
        ui.set_f_tasa_modo(0);
        ui.set_f_libre(0);
        ui.set_f_limite(false);
        ui.set_f_interes(false);
        ui.set_f_tasa("".into());
        ui.set_f_notas("".into());
        self.mostrar_formulario();
    }

    /// Abre el formulario con el préstamo actual: 1 editar, 2 refinanciar.
    fn llenar_formulario(&self, modo: i32) {
        let Some(p) = self.actual() else { return };
        let ui = self.ui();
        ui.set_f_modo(modo);
        ui.set_f_cliente(p.cliente_id as i32);
        ui.set_f_nombre(p.cliente.as_str().into());
        ui.set_f_frecuencia(Frecuencia::TODAS.iter().position(|f| *f == p.frecuencia).unwrap_or(1) as i32);
        ui.set_f_cuotas(p.resumen.cuotas.to_string().into());
        let monto = if modo == 1 { p.monto } else { p.resumen.capital_pendiente };
        ui.set_f_monto(editable(monto).into());
        ui.set_f_tasa_modo(match (p.tasa_manual && modo == 1, p.tasa == 0.0) {
            (false, _) => 0,
            (true, false) => 1,
            (true, true) => 2,
        });
        ui.set_f_libre(i32::from(p.libre));
        ui.set_f_limite(p.inicio != Fecha::SIN_LIMITE);
        ui.set_f_interes(p.tasa > 0.0);
        ui.set_f_tasa(if p.tasa_manual && modo == 1 { porcentaje(p.tasa).trim_end_matches('%').into() } else { "".into() });
        ui.set_f_notas(if modo == 1 { p.notas.as_str().into() } else { "".into() });
        self.mostrar_formulario();
        if modo == 1 && p.inicio != Fecha::SIN_LIMITE {
            ui.set_f_inicio(p.inicio.local().into());
            self.simular();
        }
    }

    fn mostrar_formulario(&self) {
        let ui = self.ui();
        ui.set_f_mas(false);
        ui.set_f_telefono("".into());
        ui.set_f_inicio("".into());
        self.inicio_auto.replace("".into());
        self.sugerir("");
        self.simular();
        ui.invoke_preparar_formulario();
        ui.set_form_prestamo(true);
    }

    fn condiciones(&self) -> Res<Condiciones> {
        let ui = self.ui();
        let frecuencia = Frecuencia::TODAS[(ui.get_f_frecuencia() as usize).min(3)];
        let monto = leer_centimos(&ui.get_f_monto()).filter(|m| *m > 0).ok_or("¿Cuánto prestas?")?;
        let libre = ui.get_f_libre() == 1;
        let cuotas = if libre {
            1
        } else {
            ui.get_f_cuotas().trim().parse().ok().filter(|n| *n >= 1 && *n <= MAX_CUOTAS)
                .ok_or_else(|| format!("El número de cuotas va de 1 a {MAX_CUOTAS}."))?
        };
        let inicio = if libre && !ui.get_f_limite() {
            Fecha::SIN_LIMITE
        } else {
            Fecha::leer_local(&ui.get_f_inicio()).ok_or("Escribe la fecha así: 25/12/2026.")?
        };
        let propia = || leer_soles(&ui.get_f_tasa()).ok_or("Escribe el interés total, en porcentaje.");
        let tasa = match (libre, ui.get_f_tasa_modo()) {
            (true, _) => Some(if ui.get_f_interes() { propia()? } else { 0.0 }),
            (false, 0) => None,
            (false, 1) => Some(propia()?),
            _ => Some(0.0),
        };
        Ok(Condiciones { monto, cuotas, frecuencia, inicio, tasa, notas: ui.get_f_notas().into(), libre })
    }

    fn simular(&self) {
        let ui = self.ui();
        let frecuencia = Frecuencia::TODAS[(ui.get_f_frecuencia() as usize).min(3)];
        if ui.get_f_inicio() == *self.inicio_auto.borrow() {
            let t: SharedString = self.hoy.get().mas(frecuencia.dias()).local().into();
            self.inicio_auto.replace(t.clone());
            ui.set_f_inicio(t);
        }
        let n: i32 = ui.get_f_cuotas().trim().parse().unwrap_or(0);
        let tasa = porcentaje(tasa_automatica(self.base.borrow().tasa_semana(), frecuencia.dias() * n.clamp(0, MAX_CUOTAS as i32)));
        let id = (ui.get_f_modo() == 1).then(|| self.prestamo.get());
        let vista = match self.condiciones().and_then(|c| self.base.borrow().simular(id, &c)) {
            Err(e) => VistaPrevia { mensaje: e.into(), tasa: tasa.into(), ..Default::default() },
            Ok(mut v) => {
                let k = self.dinero.get();
                if ui.get_f_modo() == 0 && k.capital > 0 {
                    let queda = k.disponible - v.plan.cuotas.iter().map(|c| c.capital).sum::<i64>();
                    v.avisos.push(if queda >= 0 {
                        format!("Te quedan {}", formatear(queda))
                    } else {
                        format!("Solo tienes {} para prestar", formatear(k.disponible))
                    });
                }
                let p = &v.plan;
                let nuevas: Vec<_> = p.cuotas.iter().filter(|c| !c.pagada).collect();
                let (primera, ultima) = (nuevas[0], nuevas[nuevas.len() - 1]);
                VistaPrevia {
                    ok: true,
                    cuota: formatear(p.cuota).into(),
                    plan: match nuevas.len() {
                        _ if ui.get_f_libre() == 1 => "Te debe".into(),
                        1 => "1 cuota de".into(),
                        n => format!("{n} cuotas de").into(),
                    },
                    capital: formatear(p.monto).into(),
                    interes: formatear(p.interes_total).into(),
                    total: formatear(p.total).into(),
                    fechas: if primera.fecha == Fecha::SIN_LIMITE {
                        "Paga cuando pueda".into()
                    } else if nuevas.len() == 1 {
                        format!("Paga el {}", primera.fecha.local()).into()
                    } else {
                        format!("Del {} al {}", primera.fecha.local(), ultima.fecha.local()).into()
                    },
                    tasa: tasa.into(),
                    avisos: v.avisos.join("\n\n").into(),
                    ..Default::default()
                }
            }
        };
        ui.global::<Datos>().set_vista(vista);
    }

    fn cliente_del_formulario(&self) -> Res<i64> {
        let ui = self.ui();
        if ui.get_f_cliente() != 0 {
            return Ok(ui.get_f_cliente().into());
        }
        let (nombre, telefono) = (ui.get_f_nombre(), ui.get_f_telefono());
        if telefono.trim().is_empty() {
            let buscado = simple(nombre.trim());
            if let Some(c) = self.clientes.borrow().iter().find(|c| simple(c.nombre.trim()) == buscado) {
                return Ok(c.id);
            }
        }
        self.base.borrow().guardar_cliente(&Cliente { nombre: nombre.into(), telefono: telefono.into(), ..Default::default() })
    }

    fn guardar_prestamo(&self) {
        let ui = self.ui();
        let r = (|| -> Res<&str> {
            let c = self.condiciones()?;
            Ok(match ui.get_f_modo() {
                0 => {
                    self.base.borrow().simular(None, &c)?;
                    let cliente = self.cliente_del_formulario()?;
                    self.base.borrow().crear_prestamo(cliente, &c)?;
                    "Préstamo guardado"
                }
                1 => {
                    self.base.borrow().editar_prestamo(self.prestamo.get(), &c)?;
                    "Cambios guardados"
                }
                _ => {
                    let nuevo = self.base.borrow().refinanciar(self.prestamo.get(), &c)?;
                    self.prestamo.set(nuevo);
                    "Préstamo refinanciado"
                }
            })
        })();
        if r.is_ok() {
            ui.invoke_volver();
            self.sonar("listo");
        }
        self.terminar(r);
    }

    fn formulario_cliente(&self, c: &Cliente) {
        let ui = self.ui();
        ui.set_c_id(c.id as i32);
        ui.set_c_nombre(c.nombre.as_str().into());
        ui.set_c_telefono(c.telefono.as_str().into());
        ui.set_c_dni(c.dni.as_str().into());
        ui.set_c_ubicacion(c.ubicacion.as_str().into());
        ui.set_c_notas(c.notas.as_str().into());
        ui.set_form_cliente(true);
    }

    fn guardar_cliente(&self) {
        let ui = self.ui();
        let r = self.base.borrow().guardar_cliente(&Cliente {
            id: ui.get_c_id().into(),
            nombre: ui.get_c_nombre().into(),
            telefono: ui.get_c_telefono().into(),
            dni: ui.get_c_dni().into(),
            ubicacion: ui.get_c_ubicacion().into(),
            notas: ui.get_c_notas().into(),
        });
        let id = r.as_ref().ok().copied();
        if id.is_some() {
            ui.invoke_volver();
        }
        self.terminar(r.map(|_| "Cliente guardado"));
        if let Some(id) = id {
            self.abrir_cliente(id);
        }
    }

    // ----------------------------------------------------- ajustes y datos

    /// Recién instalada pide entrar. Con datos, con cuenta o si ya se eligió
    /// seguir sin ella, no vuelve a salir.
    fn dar_bienvenida(&self) {
        let nueva = self.nube.is_some()
            && self.cuenta.borrow().is_none()
            && self.clientes.borrow().is_empty()
            && self.base.borrow().ajuste("sin-cuenta").is_none();
        self.ui().set_bienvenida(nueva);
    }

    /// La primera vez señala dónde está cada cosa. Se recuerda en un archivo
    /// aparte: traer los datos de otro celular no debe repetirla.
    fn dar_guia(&self) {
        if !self.ui().get_bienvenida() && !self.carpeta.join(GUIA).exists() {
            self.ui().invoke_empezar_guia();
        }
    }

    /// Mira si hay versión nueva. `contar`: lo pidió la persona y espera respuesta.
    fn buscar_version(&self, contar: bool) {
        self.buscado.set(Some(std::time::Instant::now()));
        std::thread::spawn(move || {
            let r = actualizar::nueva();
            en_pantalla(move |c| {
                if let Ok(Some(v)) = &r {
                    c.ui().global::<Datos>().set_version_nueva(v.into());
                    c.ui().set_luego(false);
                } else if contar {
                    c.ui().invoke_avisar(if r.is_ok() { "Ya tienes la última versión" } else { "No hay internet para buscar" }.into(), false);
                }
            });
        });
    }

    fn actualizar(&self) {
        let ui = self.ui();
        let datos = ui.global::<Datos>();
        if datos.get_bajando() >= 0 {
            return;
        }
        let (version, carpeta) = (datos.get_version_nueva().to_string(), self.carpeta.clone());
        datos.set_bajando(0);
        std::thread::spawn(move || {
            let r = actualizar::descargar(&carpeta, &version, |p| en_pantalla(move |c| c.ui().global::<Datos>().set_bajando(p)));
            en_pantalla(move |c| {
                c.ui().global::<Datos>().set_bajando(-1);
                match r {
                    Some(ruta) => plataforma::instalar(&ruta),
                    None => c.ui().invoke_avisar("No se pudo descargar. Revisa tu internet.".into(), false),
                }
            });
        });
    }

    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub fn no_se_instalo(&self, motivo: &str) {
        let texto = match motivo {
            "cancelado" => return,
            "permiso" => "Falta el permiso para instalar la versión nueva",
            _ => "Android no pudo instalarla. Prueba otra vez.",
        };
        self.ui().invoke_avisar(texto.into(), false);
    }

    fn leer_ajustes(&self) {
        let (ui, b) = (self.ui(), self.base.borrow());
        ui.set_a_negocio(self.negocio().into());
        ui.set_a_tasa(porcentaje(b.tasa_semana()).trim_end_matches('%').into());
        ui.set_a_tema(b.ajuste("tema").and_then(|t| t.parse().ok()).unwrap_or(0));
        ui.set_a_sonido(b.ajuste("sonidos").as_deref() != Some("0"));
        ui.set_a_aviso(b.ajuste("recordatorios").as_deref() != Some("0"));
        ui.set_a_avisar(b.ajuste("avisarClientes").as_deref() == Some("1"));
    }

    fn guardar_ajustes(&self) {
        let ui = self.ui();
        let negocio: String = ui.get_a_negocio().trim().chars().take(80).collect();
        self.ajustar("nombreNegocio", &negocio);
        if let Some(t) = leer_soles(&ui.get_a_tasa()).filter(|t| *t > 0.0 && *t <= 100.0) {
            self.ajustar("tasaSemana", &t.to_string());
        }
        self.pintar_inicio();
        self.programar_nube(4);
    }

    fn exportar(&self) {
        let ruta = self.carpeta.join("exportar.db");
        let r = self.base.borrow().exportar(&ruta);
        match r {
            Ok(()) => plataforma::guardar_archivo(&ruta, &format!("prestamos-{}.db", self.hoy.get().iso()), "application/octet-stream"),
            Err(e) => self.avisar(&e),
        }
    }

    fn exportar_excel(&self) {
        let ruta = self.carpeta.join("exportar.csv");
        let r = informes::csv(&self.base.borrow(), self.hoy.get())
            .and_then(|t| std::fs::write(&ruta, t).map_err(|e| format!("No se pudo crear el archivo: {e}")));
        match r {
            Ok(()) => plataforma::guardar_archivo(&ruta, &format!("prestamos-{}.csv", self.hoy.get().iso()), "text/csv"),
            Err(e) => self.avisar(&e),
        }
    }

    fn importar(&self, ruta: &Path) -> Res<()> {
        let (c, p) = self.base.borrow_mut().importar(ruta, &self.carpeta.join("anterior.db"))?;
        self.leer_ajustes();
        self.refrescar();
        plataforma::avisos(self.ui().get_a_aviso());
        self.avisar_deshacer(
            &format!("Listo: {} y {}", plural(c as i64, "cliente", "clientes"), plural(p as i64, "préstamo", "préstamos")),
            Reversible::Importacion,
        );
        Ok(())
    }

    // -------------------------------------------------- cuenta en la nube

    fn pintar_cuenta(&self, estado: &str, mal: bool) {
        let ui = self.ui();
        let d = ui.global::<Datos>();
        d.set_nube(self.nube.is_some());
        let cuenta = if self.nube.is_some() { self.cuenta.borrow().clone() } else { None };
        d.set_cuenta(cuenta.map(|c| c.correo).unwrap_or_default().into());
        d.set_cuenta_estado(estado.into());
        d.set_cuenta_mal(mal);
    }

    fn anotar_nube(&self, huella: Option<String>, revision: String) {
        if let Some(c) = self.cuenta.borrow_mut().as_mut() {
            c.huella = huella.unwrap_or_default();
            c.revision = revision;
            // Si no se pudo escribir, la próxima vez solo se compara de nuevo.
            let _ = c.guardar(&self.carpeta);
        }
    }

    fn cerrar_cuenta(&self) {
        self.cuenta.replace(None);
        Cuenta::borrar(&self.carpeta);
        self.pintar_cuenta("", false);
    }

    /// Correo y contraseña del formulario, si están escritos.
    fn formulario_cuenta(&self, con_clave: bool) -> Option<(Servidor, String, String)> {
        let ui = self.ui();
        let (correo, clave) = (ui.get_n_correo().trim().to_owned(), ui.get_n_clave().to_string());
        let falta = if !correo.contains('@') {
            "Escribe tu correo."
        } else if con_clave && clave.is_empty() {
            "Escribe tu contraseña."
        } else {
            ui.set_n_aviso("".into());
            ui.set_n_ocupado(true);
            return self.nube.clone().map(|s| (s, correo, clave));
        };
        self.respuesta_cuenta(falta, false);
        None
    }

    fn respuesta_cuenta(&self, texto: &str, bien: bool) {
        let ui = self.ui();
        ui.set_n_ocupado(false);
        ui.set_n_bien(bien);
        ui.set_n_aviso(texto.into());
    }

    fn entrar(&self) {
        let nueva = self.ui().get_n_modo() == 1;
        let Some((servidor, correo, clave)) = self.formulario_cuenta(true) else { return };
        std::thread::spawn(move || {
            let r = servidor.entrar(&correo, &clave, nueva);
            en_pantalla(move |c| c.entro(r));
        });
    }

    fn entro(&self, r: Result<Cuenta, Fallo>) {
        let cuenta = match r {
            Ok(cuenta) => cuenta,
            Err(e) => return self.respuesta_cuenta(&contar(e), false),
        };
        self.respuesta_cuenta("", true);
        let _ = cuenta.guardar(&self.carpeta);
        self.cuenta.replace(Some(cuenta));
        self.sin_elegir.set(false);
        let ui = self.ui();
        if ui.get_abierto_cuenta() {
            ui.invoke_volver();
        }
        ui.set_bienvenida(false);
        self.dar_guia();
        self.pintar_cuenta("Conectando…", false);
        self.sincronizar();
    }

    fn entrar_google(&self) {
        let Some(servidor) = &self.nube else { return };
        let ui = self.ui();
        ui.set_n_aviso("".into());
        ui.set_n_ocupado(true);
        plataforma::entrar_google(&servidor.google);
    }

    /// Android ya mostró las cuentas: llega la ficha de la elegida, o por qué no.
    pub fn google_respondio(&self, r: Result<String, String>) {
        let ficha = match r {
            Ok(ficha) => ficha,
            Err(motivo) => {
                let texto = match motivo.as_str() {
                    "cancelado" => "",
                    "sin-cuenta" => "Agrega tu cuenta de Google en los ajustes del celular, o usa tu correo.",
                    "viejo" => "Este Android es antiguo para entrar con Google. Usa tu correo.",
                    _ => "Google no respondió. Prueba otra vez o usa tu correo.",
                };
                return self.respuesta_cuenta(texto, false);
            }
        };
        let Some(servidor) = self.nube.clone() else { return };
        std::thread::spawn(move || {
            let r = servidor.entrar_google(&ficha);
            en_pantalla(move |c| c.entro(r));
        });
    }

    fn olvide(&self) {
        let Some((servidor, correo, _)) = self.formulario_cuenta(false) else { return };
        std::thread::spawn(move || {
            let r = servidor.olvide(&correo);
            en_pantalla(move |c| match r {
                Ok(()) => c.respuesta_cuenta("Si ese correo tiene cuenta, te llegará un mensaje para cambiar la contraseña.", true),
                Err(e) => c.respuesta_cuenta(&contar(e), false),
            });
        });
    }

    /// Espera un poco para juntar varios cambios en un solo envío.
    fn programar_nube(&self, segundos: u64) {
        if self.nube.is_none() || self.cuenta.borrow().is_none() || self.sin_elegir.get() {
            return;
        }
        self.reloj_nube.start(slint::TimerMode::SingleShot, std::time::Duration::from_secs(segundos), || {
            if let Some(c) = CONTROL.with_borrow(Clone::clone) {
                c.sincronizar();
            }
        });
    }

    fn sincronizar(&self) {
        let (Some(servidor), Some(cuenta)) = (self.nube.clone(), self.cuenta.borrow().clone()) else { return };
        if self.enviando.replace(true) {
            return self.otra_vez.set(true);
        }
        let carpeta = self.carpeta.clone();
        std::thread::spawn(move || {
            let r = servidor.sincronizar(&cuenta, &carpeta, ARCHIVO);
            en_pantalla(move |c| c.nube_respondio(&cuenta, r));
        });
    }

    fn nube_respondio(&self, de: &Cuenta, r: Result<Hecho, Fallo>) {
        self.enviando.set(false);
        // Mientras tanto pudo salir o entrar con otra cuenta.
        if self.cuenta.borrow().as_ref() != Some(de) {
            return self.programar_nube(0);
        }
        match r {
            Ok(Hecho::AlDia { huella, revision }) => {
                let texto = nucleo::fecha::momento(&revision).map_or_else(|| "Todo listo".into(), |t| format!("Guardado el {t}"));
                self.anotar_nube(Some(huella), revision);
                self.pintar_cuenta(&texto, false);
            }
            Ok(Hecho::Bajar { copia, local }) => {
                // Con algo a medio escribir o recién anotado, se compara otra vez.
                let ui = self.ui();
                let ocupada = ui.get_hoja() || ui.get_form_prestamo() || ui.get_form_cliente();
                if ocupada || self.base.borrow().huella().ok() != Some(local) {
                    return self.programar_nube(5);
                }
                match self.traer(&copia) {
                    Ok(()) => self.avisar("Tus datos están al día"),
                    Err(e) => self.pintar_cuenta(&e, true),
                }
            }
            Ok(Hecho::Elegir(copia)) => {
                let ui = self.ui();
                if ui.get_hoja() || ui.get_form_prestamo() || ui.get_form_cliente() {
                    return self.programar_nube(5);
                }
                self.sin_elegir.set(true);
                self.pintar_cuenta("Falta elegir qué datos usar. Toca la flecha.", true);
                let cuenta = |c: i64, p: i64| format!("{}, {}", plural(c, "cliente", "clientes"), plural(p, "préstamo", "préstamos"));
                let texto = format!(
                    "La nube: {}{}\nEste celular: {}\nLos otros se reemplazan.",
                    cuenta(copia.clientes, copia.prestamos),
                    nucleo::fecha::momento(&copia.revision).map(|t| format!(", del {t}")).unwrap_or_default(),
                    cuenta(self.clientes.borrow().len() as i64, self.prestamos.borrow().len() as i64),
                );
                self.confirmar(Pendiente::Nube(copia), "¿Qué datos usas?", &texto, "Usar estos", false);
                ui.set_h_formas(modelo(vec!["La nube".into(), "Este celular".into()]));
            }
            Err(Fallo::SinInternet) => {
                self.pintar_cuenta("Sin internet. Se guardará solo.", false);
                self.programar_nube(60);
            }
            Err(Fallo::SesionVencida) => {
                self.cerrar_cuenta();
                self.ui().set_n_correo(de.correo.as_str().into());
                self.avisar("Vuelve a entrar en tu cuenta, desde Ajustes");
            }
            Err(Fallo::Otro(e)) => self.pintar_cuenta(&e, true),
        }
        if self.otra_vez.replace(false) {
            self.programar_nube(1);
        }
    }

    /// Pone en el teléfono lo que hay en la nube. Lo de antes queda en `anterior.db`.
    fn traer(&self, copia: &Copia) -> Res<()> {
        self.base.borrow_mut().importar(&copia.archivo, &self.carpeta.join("anterior.db"))?;
        let _ = std::fs::remove_file(&copia.archivo);
        let huella = self.base.borrow().huella().ok();
        self.anotar_nube(huella, copia.revision.clone());
        self.sin_elegir.set(false);
        self.leer_ajustes();
        self.pintar_cuenta("Tus datos están al día", false);
        self.refrescar();
        plataforma::avisos(self.ui().get_a_aviso());
        Ok(())
    }

    // ------------------------------------------------- llamadas del sistema

    /// Al volver a la app puede ser otro día.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub fn al_volver(&self) {
        let hoy = Fecha::hoy();
        if hoy != self.hoy.replace(hoy) {
            let (a, m, d) = hoy.partes();
            self.mes.set((a, m));
            if self.periodo.get().0 != 3 {
                self.periodo.set(periodo_de(self.periodo.get().0, hoy));
            }
            self.ui().global::<Datos>().set_dia_elegido(d as i32);
            let _ = self.base.borrow().respaldo_diario(&self.carpeta.join("respaldos"), hoy);
            self.refrescar();
        }
        self.programar_nube(1);
        if plataforma::pidio_avisar() && !self.ui().get_bienvenida() {
            self.abrir_avisar();
        }
        self.seguir_turno();
        if self.buscado.get().is_none_or(|t| t.elapsed().as_secs() > 6 * 3600) {
            self.buscar_version(false);
        }
    }

    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub fn archivo_elegido(&self, ruta: Option<String>) {
        let Some(ruta) = ruta else { return self.avisar("No se pudo leer ese archivo.") };
        if self.prestamos.borrow().is_empty() && self.clientes.borrow().is_empty() {
            if let Err(e) = self.importar(Path::new(&ruta)) {
                self.avisar(&e);
            }
            return;
        }
        self.confirmar(Pendiente::Importar(ruta.into()), "¿Reemplazar tus datos?",
            "Lo que tienes ahora se cambia por lo que trae el archivo.", "Reemplazar", true);
    }

    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub fn archivo_guardado(&self, bien: bool) {
        self.avisar(if bien { "Archivo guardado" } else { "No se pudo guardar el archivo" });
    }
}
