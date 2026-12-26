//! Recorre la app sin ventana, con datos inventados: toca, escribe, comprueba
//! y guarda una imagen de cada pantalla.
//! `cargo run -p prestamos --example capturas -- carpeta [claro] [vacia]`

#[path = "../pruebas/descargas_falsas.rs"]
mod descargas_falsas;
#[path = "../pruebas/nube_falsa.rs"]
mod nube_falsa;

use nucleo::base::{Base, Cliente};
use nucleo::calculo::Frecuencia;
use nucleo::fecha::Fecha;
use nucleo::negocio::Condiciones;
use prestamos::{Acciones, App, Datos};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, PointerEventButton, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, Model, PhysicalSize, Rgb8Pixel};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Pantalla de un celular común. `PANTALLA=720x1280@2.25` prueba otra.
static MEDIDA: std::sync::LazyLock<(u32, u32, f32)> = std::sync::LazyLock::new(|| {
    let Ok(m) = std::env::var("PANTALLA") else { return (1080, 2280, 2.625) };
    let (lados, escala) = m.split_once('@').unwrap();
    let (ancho, alto) = lados.split_once('x').unwrap();
    (ancho.parse().unwrap(), alto.parse().unwrap(), escala.parse().unwrap())
});

/// Lo que otros hilos piden hacer en la interfaz.
type Cola = Arc<Mutex<Vec<Box<dyn FnOnce() + Send>>>>;
struct Mensajero(Cola);
impl slint::platform::EventLoopProxy for Mensajero {
    fn quit_event_loop(&self) -> Result<(), slint::EventLoopError> {
        Ok(())
    }
    fn invoke_from_event_loop(&self, f: Box<dyn FnOnce() + Send>) -> Result<(), slint::EventLoopError> {
        self.0.lock().unwrap().push(f);
        Ok(())
    }
}

struct SinVentana(Rc<MinimalSoftwareWindow>, Instant, Cola);
impl Platform for SinVentana {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
    fn new_event_loop_proxy(&self) -> Option<Box<dyn slint::platform::EventLoopProxy>> {
        Some(Box::new(Mensajero(self.2.clone())))
    }
    fn duration_since_start(&self) -> Duration {
        self.1.elapsed()
    }
}

struct Prueba {
    app: App,
    ventana: Rc<MinimalSoftwareWindow>,
    salida: PathBuf,
    cola: Cola,
}

impl Prueba {
    fn esperar(&self, ms: u64) {
        let fin = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < fin {
            slint::platform::update_timers_and_animations();
            let pendientes = std::mem::take(&mut *self.cola.lock().unwrap());
            pendientes.into_iter().for_each(|f| f());
            std::thread::sleep(Duration::from_millis(8));
        }
    }
    fn foto(&self, nombre: &str) {
        self.esperar(450);
        let mut pixeles = vec![Rgb8Pixel::default(); (MEDIDA.0 * MEDIDA.1) as usize];
        // Lo que aparece por primera vez empieza a moverse al dibujarse: la foto es la del final.
        for espera in [900, 0] {
            self.ventana.request_redraw();
            self.ventana.draw_if_needed(|r| {
                r.render(&mut pixeles, MEDIDA.0 as usize);
            });
            if espera > 0 && self.app.window().has_active_animations() {
                self.esperar(espera);
            }
        }
        let mut ppm = format!("P6 {} {} 255\n", MEDIDA.0, MEDIDA.1).into_bytes();
        ppm.extend(pixeles.iter().flat_map(|p| [p.r, p.g, p.b]));
        std::fs::write(self.salida.join(format!("{nombre}.ppm")), ppm).unwrap();
    }
    fn tocar(&self, x: f32, y: f32) {
        let position = LogicalPosition::new(x, y);
        for e in [
            WindowEvent::PointerMoved { position },
            WindowEvent::PointerPressed { position, button: PointerEventButton::Left },
            WindowEvent::PointerReleased { position, button: PointerEventButton::Left },
        ] {
            self.app.window().dispatch_event(e);
        }
        self.esperar(60);
    }
    fn escribir(&self, t: &str) {
        for c in t.chars() {
            let text: slint::SharedString = c.into();
            self.app.window().dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
            self.app.window().dispatch_event(WindowEvent::KeyReleased { text });
        }
    }
    fn arrastrar(&self, de: f32, a: f32) {
        let x = MEDIDA.0 as f32 / MEDIDA.2 / 2.0;
        let en = |y| LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        self.app.window().dispatch_event(WindowEvent::PointerPressed { position: en(de), button });
        for i in 1..=8 {
            self.app.window().dispatch_event(WindowEvent::PointerMoved { position: en(de + (a - de) * i as f32 / 8.0) });
            self.esperar(16);
        }
        self.app.window().dispatch_event(WindowEvent::PointerReleased { position: en(a), button });
        self.esperar(500);
    }
    fn atras(&self) {
        let text: slint::SharedString = slint::platform::Key::Back.into();
        self.app.window().dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        self.app.window().dispatch_event(WindowEvent::KeyReleased { text });
        self.esperar(300);
    }
}

fn sembrar(carpeta: &Path) {
    let b = Base::abrir(&carpeta.join("prestamos.db")).unwrap();
    let hoy = Fecha::hoy();
    b.guardar_ajuste("nombreNegocio", "Créditos El Sol").unwrap();
    b.agregar_capital(700_000, hoy.mas(-160), "Ahorros").unwrap();
    let gente = [
        ("Rosa Quispe Mamani", "987654321", 50_000, 8, Frecuencia::Semanal, -28, 3),
        ("Luis Alberto Huamán", "912345678", 120_000, 12, Frecuencia::Semanal, -35, 5),
        ("Carmen Flores", "", 30_000, 20, Frecuencia::Diaria, -6, 6),
        ("José Ñahui Paredes", "998877665", 200_000, 4, Frecuencia::Mensual, -60, 2),
        ("María Fernanda Castillo Bustamante", "955443322", 80_000, 6, Frecuencia::Quincenal, -45, 1),
        ("Pedro Rojas", "944556677", 15_000, 4, Frecuencia::Semanal, -40, 4),
    ];
    for (nombre, tel, monto, cuotas, frecuencia, inicio, pagadas) in gente {
        let c = b.guardar_cliente(&Cliente { nombre: nombre.into(), telefono: tel.into(), ..Default::default() }).unwrap();
        let inicio = hoy.mas(inicio);
        let id = b.crear_prestamo(c, &Condiciones { monto, cuotas, frecuencia, inicio, tasa: None, notas: String::new(), libre: false }).unwrap();
        for n in 1..=pagadas {
            let f = inicio.mas((n as i32 - 1) * frecuencia.dias());
            b.cobrar(id, n, if f > hoy { hoy } else { f }, n % 3 == 0).unwrap();
        }
    }
    b.abonar(2, 5_000, hoy.mas(-1), "Adelantó en la feria").unwrap();
    let hermano = b.guardar_cliente(&Cliente { nombre: "Tito (hermano)".into(), ..Default::default() }).unwrap();
    let libre = Condiciones { monto: 30_000, cuotas: 1, frecuencia: Frecuencia::Diaria, inicio: Fecha::SIN_LIMITE, tasa: None, notas: String::new(), libre: true };
    let id = b.crear_prestamo(hermano, &libre).unwrap();
    b.abonar(id, 2_000, hoy.mas(-3), "").unwrap();
    b.abonar(id, 5_050, hoy.mas(-1), "Yape").unwrap();
    // Rosa ya había terminado otro préstamo.
    let viejo = Condiciones { monto: 20_000, cuotas: 2, frecuencia: Frecuencia::Semanal, inicio: hoy.mas(-90), tasa: None, notas: String::new(), libre: false };
    let id = b.crear_prestamo(1, &viejo).unwrap();
    b.cobrar(id, 1, hoy.mas(-90), false).unwrap();
    b.cobrar(id, 2, hoy.mas(-83), false).unwrap();
    b.sacar_capital(80_000, hoy.mas(-12), "Arreglo de la moto", Some(hoy.mas(2))).unwrap();
}

/// Crear la cuenta, entrar desde otro celular y resolver un choque.
fn cuenta(p: Prueba, nube: &Mutex<nube_falsa::Estado>) {
    let subidas = || nube.lock().unwrap().subidas;
    let hasta = |p: &Prueba, que: &str, listo: &dyn Fn() -> bool| {
        for _ in 0..100 {
            if listo() {
                return;
            }
            p.esperar(100);
        }
        panic!("no llegó: {que}");
    };
    let clientes = {
        let (d, a) = (p.app.global::<Datos>(), p.app.global::<Acciones>());
        assert!(d.get_nube() && d.get_cuenta() == "");
        p.app.invoke_abrir_cuenta();
        p.app.set_n_otro(true);
        p.app.set_n_modo(1);
        p.app.set_n_correo("yo@correo.com".into());
        p.app.set_n_clave("123".into());
        a.invoke_entrar();
        hasta(&p, "aviso de contraseña", &|| p.app.get_n_aviso() != "");
        p.foto("17-cuenta-error");
        p.app.set_n_clave("secreta".into());
        a.invoke_entrar();
        hasta(&p, "primera subida", &|| d.get_cuenta_estado().starts_with("Guardado el"));
        assert_eq!((p.app.get_abierto_cuenta(), subidas()), (false, 1));
        p.app.set_abierto_ajustes(true);
        p.foto("18-ajustes-cuenta");
        p.atras();
        // Un cambio se sube solo.
        let c = d.get_cobros().iter().find(|f| f.tipo == 1).unwrap();
        a.invoke_cobrar(c.prestamo, c.numero);
        a.invoke_aceptar_hoja();
        hasta(&p, "subida automática", &|| subidas() == 2);
        d.get_clientes().row_count()
    };
    // Otro celular, vacío: entra y ve lo mismo.
    let datos = p.salida.join("datos2");
    let _ = std::fs::remove_dir_all(&datos);
    std::fs::create_dir_all(&datos).unwrap();
    let Prueba { app: vieja, ventana, salida, cola } = p;
    vieja.hide().unwrap();
    drop(vieja);
    let app = prestamos::preparar(&datos).unwrap();
    app.window().dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: MEDIDA.2 });
    ventana.set_size(PhysicalSize::new(MEDIDA.0, MEDIDA.1));
    app.show().unwrap();
    let p = Prueba { app, ventana, salida, cola };
    let (d, a) = (p.app.global::<Datos>(), p.app.global::<Acciones>());
    assert!(p.app.get_bienvenida());
    p.foto("19-celular-nuevo");
    p.app.invoke_abrir_cuenta();
    p.foto("20-entrar");
    a.invoke_entrar_google();
    hasta(&p, "datos en el celular nuevo", &|| d.get_clientes().row_count() == clientes);
    assert!(!p.app.get_bienvenida() && !p.app.get_abierto_cuenta());
    p.app.invoke_cerrar_guia();
    p.esperar(300);
    p.foto("21-recuperado");
    // La nube cambió y este celular también: pregunta, y gana el elegido.
    for v in nube.lock().unwrap().copias.values_mut() {
        v["updateTime"] = "2026-12-26T18:00:00.5Z".into();
        v["fields"]["huella"]["stringValue"] = "otra".into();
    }
    let c = d.get_cobros().iter().find(|f| f.tipo == 1).unwrap();
    a.invoke_cobrar(c.prestamo, c.numero);
    a.invoke_aceptar_hoja();
    hasta(&p, "pregunta", &|| p.app.get_hoja());
    p.foto("22-elegir");
    let antes = subidas();
    p.app.set_h_forma(1);
    a.invoke_aceptar_hoja();
    hasta(&p, "subir lo de este celular", &|| subidas() == antes + 1);
    a.invoke_salir();
    a.invoke_aceptar_hoja();
    assert!(d.get_cuenta() == "" && !datos.join("cuenta.json").exists());
    assert_eq!(d.get_clientes().row_count(), clientes);

    // Una versión nueva: aparece, se deja para luego y se descarga.
    assert_eq!(d.get_version_nueva(), "");
    std::env::set_var("KUOTA_DESCARGAS", descargas_falsas::abrir());
    a.invoke_buscar_version();
    hasta(&p, "versión nueva", &|| d.get_version_nueva() == "99.0.0");
    p.esperar(400);
    p.foto("23-version-nueva");
    a.invoke_actualizar();
    hasta(&p, "descarga", &|| datos.join("actualizacion/99.0.0.apk").exists() && d.get_bajando() == -1);
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let salida = PathBuf::from(&args[1]);
    let datos = salida.join("datos");
    let _ = std::fs::remove_dir_all(&datos);
    std::fs::create_dir_all(&datos).unwrap();
    let vacia = args.iter().any(|a| a == "vacia");
    if !vacia {
        sembrar(&datos);
    }

    let (url, nube) = nube_falsa::abrir();
    std::env::set_var("PRESTAMOS_NUBE", url);
    let cola = Cola::default();
    let ventana = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(SinVentana(ventana.clone(), Instant::now(), cola.clone()))).unwrap();
    let app = prestamos::preparar(&datos).unwrap();
    app.window().dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: MEDIDA.2 });
    ventana.set_size(PhysicalSize::new(MEDIDA.0, MEDIDA.1));
    app.show().unwrap();
    app.set_a_tema(i32::from(args.iter().any(|a| a == "claro")));
    let p = Prueba { app, ventana, salida, cola };
    let (d, a) = (p.app.global::<Datos>(), p.app.global::<Acciones>());
    let (w, h) = (MEDIDA.0 as f32 / MEDIDA.2, MEDIDA.1 as f32 / MEDIDA.2);
    p.esperar(100);
    assert_eq!(p.app.get_bienvenida(), vacia, "la bienvenida es solo para quien empieza");
    if vacia {
        // Atrás no la salta; seguir sin cuenta avisa antes y no vuelve a preguntar.
        p.foto("00-bienvenida");
        p.atras();
        assert!(p.app.get_bienvenida());
        p.tocar(w / 2.0, h - 40.0);
        assert!(p.app.get_hoja(), "no advirtió");
        p.foto("00b-sin-cuenta");
        p.atras();
        assert!(!p.app.get_hoja() && p.app.get_bienvenida());
        p.tocar(w / 2.0, h - 104.0);
        p.esperar(300);
        assert!(p.app.get_abierto_cuenta() && p.app.get_n_otro(), "no abrió el correo");
        p.foto("00c-correo");
        p.atras();
        a.invoke_sin_cuenta();
        a.invoke_aceptar_hoja();
        assert!(!p.app.get_hoja() && !p.app.get_bienvenida());
        p.foto("01-inicio");
        // La guía sale al entrar y pasa por sus seis partes.
        for i in 1..=6 {
            assert_eq!(p.app.get_guia(), i);
            p.esperar(500);
            assert_eq!(p.app.get_pestana(), i32::from(i == 3));
            p.foto(&format!("02-guia-{i}"));
            // «Siguiente» está abajo a la derecha de su tarjeta: se toca lo señalado.
            p.app.set_guia(if i < 6 { i + 1 } else { 0 });
        }
        a.invoke_guia_vista();
        let otra = prestamos::preparar(&datos).unwrap();
        assert!(!otra.get_bienvenida() && otra.get_guia() == 0, "volvió a preguntar");
        return;
    }
    assert_eq!(p.app.get_guia(), 1, "la guía sale la primera vez");
    p.atras();
    assert!(p.app.get_guia() == 0 && datos.join("guia-vista").exists());
    p.esperar(800);
    p.foto("01-inicio");

    // Inicio completo: baja hasta la gráfica.
    p.arrastrar(h * 0.8, h * 0.1);
    p.arrastrar(h * 0.8, h * 0.1);
    p.foto("01b-inicio-abajo");

    // Navegar tocando la barra de abajo de verdad.
    for (i, va, nombre) in [(1.5, 1, "02-cobros"), (2.5, 3, "04-clientes")] {
        p.tocar(w * i / 4.0, h - 32.0);
        assert_eq!(p.app.get_pestana(), va, "la barra no cambió de pestaña");
        p.foto(nombre);
    }
    p.tocar(w * 0.75, 82.0);
    assert_eq!(p.app.get_pestana(), 2, "no pasó de clientes a préstamos");
    p.foto("03-prestamos");
    // Ajustes se abre desde dentro de un préstamo, y atrás regresa a él.
    a.invoke_abrir_prestamo(1);
    p.esperar(350);
    p.tocar(w * 3.5 / 4.0, h - 32.0);
    assert!(p.app.get_abierto_ajustes());
    p.foto("03b-ajustes");
    p.atras();
    assert!(!p.app.get_abierto_ajustes() && p.app.get_abierto_prestamo());
    p.tocar(w * 0.5 / 4.0, h - 32.0);
    assert!(!p.app.get_abierto_prestamo() && p.app.get_pestana() == 0);
    // Desde Inicio, tocar tu dinero abre el detalle; atrás regresa.
    p.arrastrar(h * 0.1, h * 0.9);
    p.arrastrar(h * 0.1, h * 0.9);
    p.tocar(w / 2.0, 140.0);
    assert_eq!((p.app.get_pestana(), p.app.get_parte_dinero()), (4, 1), "tu dinero no abrió");
    p.app.set_parte_dinero(0);
    p.foto("05-dinero");
    // Ganancias: los periodos, tocar una barra y elegir días.
    p.tocar(w / 2.0, h * 0.42);
    p.foto("05b-barra-tocada");
    a.invoke_mover_periodo(1);
    assert!(!d.get_ganado().sigue, "dejó pasar al futuro");
    for (i, nombre) in ["semana", "mes", "anio"].iter().enumerate() {
        a.invoke_elegir_periodo(i as i32);
        assert_eq!(d.get_periodo(), i as i32);
        p.foto(&format!("05c-{nombre}"));
        let titulo = d.get_ganado().titulo;
        a.invoke_mover_periodo(-1);
        assert!(d.get_ganado().titulo != titulo && d.get_ganado().sigue);
        a.invoke_mover_periodo(1);
        assert_eq!(d.get_ganado().titulo, titulo);
    }
    a.invoke_elegir_periodo(3);
    assert_eq!(d.get_periodo(), 2, "cambió antes de aceptar");
    p.foto("05d-dias");
    let hasta = p.app.get_h_fecha();
    p.app.set_h_fecha2(hasta.clone());
    p.app.set_h_fecha(p.app.get_h_fecha2());
    p.app.set_h_fecha2("01/01/2099".into());
    a.invoke_aceptar_hoja();
    assert!(p.app.get_h_error() != "", "aceptó fechas al revés");
    p.app.set_h_fecha2("01/01/2020".into());
    a.invoke_aceptar_hoja();
    assert!(!p.app.get_hoja() && d.get_periodo() == 3);
    assert_eq!(d.get_ganado().interes, d.get_inicio().interes, "todo lo ganado no cuadra");
    // Historial y sus filtros.
    p.app.set_parte_dinero(2);
    p.foto("05e-historial");
    let todo = d.get_historial().iter().filter(|f| (1..4).contains(&f.tipo)).count();
    let mut partes = 0;
    for i in 1..4 {
        p.app.set_filtro_historial(i);
        a.invoke_filtrar_historial(i);
        let n = d.get_historial().iter().filter(|f| f.tipo == i).count();
        assert!(n > 0, "historial {i} vacío");
        partes += n;
    }
    assert_eq!(partes, todo);
    p.app.set_menu(6);
    p.foto("05f-filtro");
    p.atras();
    p.app.set_filtro_historial(0);
    a.invoke_elegir_periodo(1);
    p.app.set_parte_dinero(1);
    p.foto("05g-capital");
    p.tocar(w * 1.5 / 4.0, h - 32.0);
    p.app.set_modo_cobros(1);
    p.foto("06-calendario");
    p.app.set_modo_cobros(0);

    // Recordarles a todos: un chat tras otro, y nadie recibe dos.
    p.tocar(w - 60.0, 30.0);
    p.esperar(350);
    assert!(p.app.get_abierto_avisar(), "no abrió los recordatorios");
    p.foto("08a-recordar");
    let mut enviados = 0;
    for grupo in 0..3 {
        d.set_avisar_grupo(grupo);
        a.invoke_elegir_avisar();
        let faltan = d.get_avisar_faltan();
        enviados += faltan;
        if faltan > 0 {
            a.invoke_avisar_todos();
            p.esperar(100);
            if faltan > 1 {
                assert!(d.get_avisar_sigue() != "" && d.get_avisar_faltan() == faltan - 1, "abrió más de uno a la vez");
                p.foto("08b-sigue");
                a.invoke_parar_avisar();
                p.esperar(2200);
                assert_eq!(d.get_avisar_faltan(), faltan - 1, "no paró");
                a.invoke_avisar_todos();
            }
            p.esperar(2100 * faltan as u64);
        }
        assert_eq!(d.get_avisar_faltan(), 0);
        assert!(d.get_avisar_sigue() == "" && d.get_avisar().iter().all(|f| f.estado != 0));
    }
    assert!(enviados > 1);
    p.foto("08c-avisados");
    p.app.set_ver_mensaje(true);
    p.app.set_a_mensaje("Hola {nombre}, son {monto}".into());
    a.invoke_guardar_mensaje();
    assert!(d.get_mensaje_propio() && d.get_avisar_ejemplo().contains("S/ ") && !d.get_avisar_ejemplo().contains('{'));
    a.invoke_mensaje_de_antes();
    assert!(!d.get_mensaje_propio() && p.app.get_a_mensaje().contains("Créditos El Sol"));
    p.foto("08d-mensaje");
    p.arrastrar(h * 0.8, h * 0.1);
    p.foto("08e-mensaje-abajo");
    p.app.set_ver_mensaje(false);
    assert_eq!(prestamos::faltan_avisar(&datos), 0);
    a.invoke_cambiar_avisar(true);
    std::fs::remove_file(datos.join("avisados")).unwrap();
    assert!(prestamos::faltan_avisar(&datos) > 0, "la notificación no ofrecería avisar");
    p.atras();
    assert!(!p.app.get_abierto_avisar());

    // Cobrar desde la lista y deshacer.
    let antes = d.get_cobros().row_count();
    let primera = d.get_cobros().iter().find(|f| f.tipo == 1).unwrap();
    let sigue = || d.get_cobros().iter().any(|f| (f.prestamo, f.numero) == (primera.prestamo, primera.numero));
    a.invoke_cobrar(primera.prestamo, primera.numero);
    p.foto("07a-pago-todo");
    a.invoke_aceptar_hoja();
    p.foto("07b-cobrado");
    assert!(!sigue());
    a.invoke_deshacer();
    assert!(sigue() && d.get_cobros().row_count() == antes);
    // Una parte hoy y el resto otro día.
    a.invoke_cobrar(primera.prestamo, primera.numero);
    p.app.set_h_forma(1);
    a.invoke_calcular_hoja();
    a.invoke_aceptar_hoja();
    assert!(p.app.get_h_error() != "", "aceptó una parte sin monto");
    p.app.set_h_monto("50".into());
    a.invoke_calcular_hoja();
    p.foto("07c-una-parte");
    a.invoke_aceptar_hoja();
    assert!(!p.app.get_hoja(), "{}", p.app.get_h_error());
    let resto = d.get_cobros().iter().find(|f| (f.prestamo, f.numero) == (primera.prestamo, primera.numero)).unwrap();
    assert!(resto.tono != 2 && resto.monto != primera.monto);
    a.invoke_deshacer();
    // Aplazar con las siguientes.
    a.invoke_cobrar(primera.prestamo, primera.numero);
    p.app.set_h_forma(2);
    a.invoke_calcular_hoja();
    p.foto("07d-aplazar");
    a.invoke_aceptar_hoja();
    assert!(!p.app.get_hoja(), "{}", p.app.get_h_error());
    a.invoke_deshacer();
    assert_eq!(d.get_cobros().row_count(), antes);
    // Sacar capital y prometer reponerlo.
    let libre = d.get_dinero().disponible;
    a.invoke_sacar_capital();
    p.app.set_h_monto("100".into());
    p.app.set_h_opcion_puesta(true);
    a.invoke_calcular_hoja();
    p.foto("07e-sacar");
    a.invoke_aceptar_hoja();
    assert!(!p.app.get_hoja() && d.get_dinero().disponible != libre);
    assert_eq!(d.get_por_reponer().row_count(), 2);
    a.invoke_reponer(d.get_por_reponer().iter().last().unwrap().id);
    a.invoke_aceptar_hoja();
    assert_eq!((d.get_por_reponer().row_count(), d.get_dinero().disponible), (1, libre));

    p.app.set_menu(7);
    p.foto("07f-menu");
    p.atras();
    assert_eq!(p.app.get_menu(), 0);
    // Familiar: tocarlo en Cobros pide el pago; se descuenta de lo que debe.
    let tito = d.get_cobros().iter().find(|f| f.cliente.starts_with("Tito")).unwrap();
    a.invoke_cobrar(tito.prestamo, tito.numero);
    p.app.set_h_monto("30".into());
    a.invoke_calcular_hoja();
    p.foto("07g-pago-libre");
    a.invoke_aceptar_hoja();
    a.invoke_abrir_prestamo(tito.prestamo);
    assert_eq!((d.get_prestamo().falta.as_str(), d.get_abonos().row_count()), ("S/ 199.50", 3));
    p.foto("07h-familiar");
    p.atras();
    a.invoke_abrir_prestamo(2);
    p.foto("08-prestamo");
    a.invoke_abonar();
    p.foto("09-abono");
    a.invoke_aceptar_hoja();
    assert!(p.app.get_h_error() != "", "aceptó un abono vacío");
    p.app.set_h_monto("60,5".into());
    a.invoke_aceptar_hoja();
    assert!(!p.app.get_hoja());
    assert_eq!(d.get_abonos().row_count(), 2);
    a.invoke_editar_prestamo();
    p.foto("10-editar");
    p.atras();
    assert!(!p.app.get_form_prestamo() && p.app.get_abierto_prestamo(), "atrás cerró de más");
    p.atras();
    assert!(!p.app.get_abierto_prestamo());

    a.invoke_abrir_cliente(1);
    p.foto("11-cliente");
    assert_eq!((d.get_del_cliente().row_count(), d.get_culminados().row_count()), (1, 1));
    assert!(d.get_culminados().iter().all(|f| f.hecho) && d.get_del_cliente().iter().all(|f| !f.hecho));
    p.atras();
    p.app.set_abierto_ajustes(true);
    p.foto("12-ajustes");
    p.atras();

    // Préstamo nuevo con cliente nuevo, tocando y escribiendo.
    let n = d.get_clientes().row_count();
    a.invoke_nuevo_prestamo(0);
    p.esperar(350);
    p.tocar(w / 2.0, 118.0);
    p.escribir("Mar");
    assert_eq!(p.app.get_f_nombre(), "Mar", "no se pudo escribir en el campo");
    p.foto("13-buscar-cliente");
    p.escribir("tín Soto");
    p.app.set_f_monto("200".into());
    a.invoke_simular();
    let v = d.get_vista();
    assert!(v.ok && v.cuota == "S/ 60.00", "vista previa: {} {}", v.cuota, v.mensaje);
    p.foto("14-nuevo");
    p.app.set_f_libre(1);
    a.invoke_simular();
    assert_eq!(d.get_vista().interes, "S/ 0.00");
    p.foto("15-libre");
    p.app.set_f_libre(0);
    p.app.set_f_mas(true);
    a.invoke_simular();
    p.foto("16-nuevo-mas");
    a.invoke_guardar_prestamo();
    p.esperar(350);
    assert!(!p.app.get_form_prestamo());
    assert_eq!(d.get_clientes().row_count(), n + 1);
    while p.app.get_pestana() != 0 {
        p.atras();
    }
    cuenta(p, &nube);
    println!("recorrido completo");
}
