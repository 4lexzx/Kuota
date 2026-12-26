#[path = "../pruebas/nube_falsa.rs"]
mod nube_falsa;

use nucleo::base::{Base, Cliente};
use prestamos::nube::{Cuenta, Fallo, Hecho, Servidor};
use std::path::{Path, PathBuf};

struct Celular(PathBuf, Cuenta);

impl Celular {
    fn nuevo(s: &Servidor, nombre: &str, crear: bool) -> Self {
        let dir = std::env::temp_dir().join(format!("prestamos-nube-{}-{nombre}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Base::abrir(&dir.join("p.db")).unwrap();
        Celular(dir, s.entrar("yo@correo.com", "secreta", crear).unwrap())
    }
    fn base(&self) -> Base {
        Base::abrir(&self.0.join("p.db")).unwrap()
    }
    fn anotar(&self, nombre: &str) {
        self.base().guardar_cliente(&Cliente { nombre: nombre.into(), ..Default::default() }).unwrap();
    }
    fn clientes(&self) -> Vec<String> {
        self.base().clientes().unwrap().into_iter().map(|c| c.nombre).collect()
    }
    fn traer(&mut self, archivo: &Path, revision: String) {
        let mut b = self.base();
        b.importar(archivo, &self.0.join("anterior.db")).unwrap();
        self.1.huella = b.huella().unwrap();
        self.1.revision = revision;
    }
    fn sincronizar(&mut self, s: &Servidor) -> &'static str {
        match s.sincronizar(&self.1, &self.0, "p.db").unwrap() {
            Hecho::AlDia { huella, revision } => {
                (self.1.huella, self.1.revision) = (huella, revision);
                "al día"
            }
            Hecho::Bajar { copia, .. } => {
                self.traer(&copia.archivo, copia.revision);
                "bajó"
            }
            Hecho::Elegir(_) => "elegir",
        }
    }
}

impl Drop for Celular {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn dos_celulares_sin_perder_nada() {
    let (url, nube) = nube_falsa::abrir();
    let s = Servidor::de_prueba(&url);
    let subidas = || nube.lock().unwrap().subidas;
    let mut a = Celular::nuevo(&s, "a", true);
    // Vacío no crea nada en la nube.
    assert_eq!((a.sincronizar(&s), subidas()), ("al día", 0));
    a.anotar("Ana");
    assert_eq!((a.sincronizar(&s), subidas()), ("al día", 1));
    // Sin cambios no vuelve a subir.
    assert_eq!((a.sincronizar(&s), subidas()), ("al día", 1));

    // Celular nuevo: entra y aparece todo, sin preguntar.
    let mut b = Celular::nuevo(&s, "b", false);
    assert_eq!(b.sincronizar(&s), "bajó");
    assert_eq!(b.clientes(), ["Ana"]);
    assert_eq!((b.sincronizar(&s), subidas()), ("al día", 1));
    b.anotar("Beto");
    assert_eq!(b.sincronizar(&s), "al día");
    assert_eq!(a.sincronizar(&s), "bajó");
    assert_eq!(a.clientes(), ["Ana", "Beto"]);

    // Los dos cambian a la vez: se pregunta, y la nube no se toca.
    a.anotar("Carla");
    b.anotar("Dora");
    assert_eq!(b.sincronizar(&s), "al día");
    let antes = subidas();
    let Hecho::Elegir(copia) = s.sincronizar(&a.1, &a.0, "p.db").unwrap() else { panic!("debía preguntar") };
    assert_eq!((copia.clientes, subidas()), (3, antes));
    // "Este celular": se acepta la revisión vista y gana lo local.
    a.1.revision = copia.revision;
    assert_eq!(a.sincronizar(&s), "al día");
    assert_eq!(b.sincronizar(&s), "bajó");
    assert_eq!(b.clientes(), ["Ana", "Beto", "Carla"]);

    // Un teléfono que se quedó vacío nunca borra la nube por su cuenta.
    for c in b.base().clientes().unwrap() {
        b.base().borrar_cliente(c.id).unwrap();
    }
    let antes = subidas();
    assert_eq!((b.sincronizar(&s), subidas()), ("elegir", antes));
}

#[test]
fn errores_claros() {
    let (url, _nube) = nube_falsa::abrir();
    let s = Servidor::de_prueba(&url);
    let motivo = |r: Result<Cuenta, Fallo>| match r {
        Err(Fallo::Otro(t)) => t,
        otro => panic!("{otro:?}"),
    };
    assert!(motivo(s.entrar("yo@correo.com", "123", true)).contains("6 letras"));
    let c = s.entrar("yo@correo.com", "secreta", true).unwrap();
    assert!(motivo(s.entrar("yo@correo.com", "secreta", true)).contains("ya tiene cuenta"));
    assert!(motivo(s.entrar("yo@correo.com", "otra-clave", false)).contains("no coinciden"));
    // Google con el mismo correo es la misma cuenta.
    assert_eq!(s.entrar_google("yo@correo.com").unwrap(), c);
    assert!(motivo(s.entrar_google("mala")).contains("no respondió"));
    s.olvide("yo@correo.com").unwrap();
    let dir = std::env::temp_dir().join(format!("prestamos-cuenta-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    c.guardar(&dir).unwrap();
    assert_eq!(Cuenta::leer(&dir), Some(c.clone()));
    Cuenta::borrar(&dir);
    assert_eq!(Cuenta::leer(&dir), None);
    let nadie = Servidor::de_prueba("http://127.0.0.1:9");
    assert!(matches!(nadie.sincronizar(&c, &dir, "p.db"), Err(Fallo::SinInternet)));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Contra el Firebase de verdad, sin crear nada:
/// `cargo test -p prestamos --test nube -- --ignored`
#[test]
#[ignore = "necesita internet"]
fn proyecto_real_responde() {
    let s = Servidor::de_la_app().unwrap();
    let motivo = |clave: &str, nueva| match s.entrar("nadie@example.com", clave, nueva) {
        Err(Fallo::Otro(t)) => t,
        otro => panic!("{otro:?}"),
    };
    assert!(motivo("no-existe-1", false).contains("no coinciden"));
    assert!(motivo("123", true).contains("6 letras"));
    // Google está activado y rechaza una ficha inventada.
    assert!(matches!(s.entrar_google("inventada"), Err(Fallo::Otro(_))));
}
