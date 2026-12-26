//! Tu cuenta: guarda en Firebase la última versión completa de tus datos.
//!
//! El teléfono manda: la app trabaja siempre con su base local y esto corre
//! aparte. Cada subida dice sobre qué versión se hizo, así que un celular
//! nunca pisa sin preguntar lo que guardó otro.

use base64::{engine::general_purpose::STANDARD, Engine};
use nucleo::base::Base;
use nucleo::fecha::Fecha;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Firestore admite hasta 1 MiB por documento, y en base64 no cuenta el aumento.
const MAXIMO: usize = 1_000_000;
const DESCOMPRIMIDO: u64 = 64 << 20;

#[derive(Clone)]
pub struct Servidor {
    cuentas: String,
    sesion: String,
    copias: String,
    clave: String,
    /// Identifica la app ante "Continuar con Google".
    pub google: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cuenta {
    uid: String,
    pub correo: String,
    refresco: String,
    /// Cómo estaban los datos la última vez que teléfono y nube coincidieron.
    pub huella: String,
    /// Versión de la nube en ese momento.
    pub revision: String,
}

#[derive(Debug)]
pub enum Fallo {
    SinInternet,
    SesionVencida,
    Otro(String),
}

/// Una versión guardada en la nube, ya descargada en `archivo`.
#[derive(Clone, Debug)]
pub struct Copia {
    pub archivo: PathBuf,
    pub revision: String,
    pub clientes: i64,
    pub prestamos: i64,
}

#[derive(Debug)]
pub enum Hecho {
    /// Teléfono y nube coinciden (o no hay nada que guardar todavía).
    AlDia { huella: String, revision: String },
    /// La nube tiene algo más nuevo. `local` es la huella que se comparó.
    Bajar { copia: Copia, local: String },
    /// Los dos cambiaron por su lado: decide la persona.
    Elegir(Copia),
}

impl From<String> for Fallo {
    fn from(e: String) -> Self {
        Fallo::Otro(e)
    }
}

impl Servidor {
    /// El proyecto de `nube.txt`; sin él la app funciona solo en el teléfono.
    pub fn de_la_app() -> Option<Self> {
        #[cfg(not(target_os = "android"))]
        if let Ok(url) = std::env::var("PRESTAMOS_NUBE") {
            return Some(Self::de_prueba(&url));
        }
        let dato = |nombre: &str| {
            include_str!("../nube.txt").lines().find_map(|l| l.strip_prefix(nombre)).map(str::trim).filter(|v| !v.is_empty())
        };
        Some(Servidor {
            cuentas: "https://identitytoolkit.googleapis.com/v1/accounts".into(),
            sesion: "https://securetoken.googleapis.com/v1/token".into(),
            copias: format!("https://firestore.googleapis.com/v1/projects/{}/databases/(default)/documents/copias", dato("proyecto=")?),
            clave: dato("clave=")?.into(),
            google: dato("google=")?.into(),
        })
    }

    pub fn de_prueba(url: &str) -> Self {
        Servidor { cuentas: format!("{url}/accounts"), sesion: format!("{url}/token"), copias: format!("{url}/copias"), clave: "prueba".into(), google: "prueba".into() }
    }

    fn pedir(&self, metodo: &str, url: &str, ficha: Option<&str>, tipo: &str, cuerpo: Vec<u8>) -> Result<(u16, Value), Fallo> {
        let agente: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_global(Some(Duration::from_secs(45)))
            .build()
            .into();
        let mut p = ureq::http::Request::builder().method(metodo).uri(url).header("X-Goog-Api-Key", &self.clave);
        if !tipo.is_empty() {
            p = p.header("Content-Type", tipo);
        }
        if let Some(f) = ficha {
            p = p.header("Authorization", format!("Bearer {f}"));
        }
        let no = |_| Fallo::SinInternet;
        let mut r = if metodo == "GET" {
            agente.run(p.body(()).map_err(|e| Fallo::Otro(e.to_string()))?).map_err(no)?
        } else {
            agente.run(p.body(cuerpo).map_err(|e| Fallo::Otro(e.to_string()))?).map_err(no)?
        };
        let bytes = r.body_mut().with_config().limit(8 << 20).read_to_vec().map_err(no)?;
        Ok((r.status().as_u16(), serde_json::from_slice(&bytes).unwrap_or(Value::Null)))
    }

    fn cuenta(&self, accion: &str, cuerpo: Value) -> Result<Value, Fallo> {
        let url = format!("{}:{accion}", self.cuentas);
        let (estado, v) = self.pedir("POST", &url, None, "application/json", cuerpo.to_string().into_bytes())?;
        if estado == 200 { Ok(v) } else { Err(Fallo::Otro(explicar(&v))) }
    }

    pub fn entrar(&self, correo: &str, clave: &str, nueva: bool) -> Result<Cuenta, Fallo> {
        let accion = if nueva { "signUp" } else { "signInWithPassword" };
        let v = self.cuenta(accion, json!({"email": correo, "password": clave, "returnSecureToken": true}))?;
        abrir_cuenta(&v, correo)
    }

    /// Entra con la ficha que da Google; si es la primera vez, crea la cuenta.
    pub fn entrar_google(&self, ficha: &str) -> Result<Cuenta, Fallo> {
        let datos = format!("id_token={}&providerId=google.com", codificar(ficha));
        let v = self.cuenta("signInWithIdp", json!({"postBody": datos, "requestUri": "http://localhost", "returnSecureToken": true}))?;
        abrir_cuenta(&v, &texto(&v["email"]))
    }

    pub fn olvide(&self, correo: &str) -> Result<(), Fallo> {
        self.cuenta("sendOobCode", json!({"requestType": "PASSWORD_RESET", "email": correo})).map(drop)
    }

    fn ficha(&self, c: &Cuenta) -> Result<String, Fallo> {
        let cuerpo = format!("grant_type=refresh_token&refresh_token={}", codificar(&c.refresco)).into_bytes();
        let (estado, v) = self.pedir("POST", &self.sesion, None, "application/x-www-form-urlencoded", cuerpo)?;
        match (estado, v["id_token"].as_str()) {
            (200, Some(t)) => Ok(t.into()),
            (400 | 401 | 403, _) => {
                let motivo = texto(&v["error"]["message"]);
                let vencida = ["TOKEN_EXPIRED", "INVALID_REFRESH_TOKEN", "USER_NOT_FOUND", "USER_DISABLED"];
                Err(if vencida.iter().any(|m| motivo.starts_with(m)) { Fallo::SesionVencida } else { Fallo::Otro(explicar(&v)) })
            }
            _ => Err(Fallo::SinInternet),
        }
    }

    /// Compara el teléfono con la nube y sube lo que falte. Corre en otro hilo.
    pub fn sincronizar(&self, c: &Cuenta, carpeta: &Path, base: &str) -> Result<Hecho, Fallo> {
        let ficha = self.ficha(c)?;
        // Si otro celular guarda justo en medio, se vuelve a comparar.
        for _ in 0..3 {
            if let Some(h) = self.intentar(c, &ficha, carpeta, base)? {
                return Ok(h);
            }
        }
        Err(Fallo::SinInternet)
    }

    fn intentar(&self, c: &Cuenta, ficha: &str, carpeta: &Path, base: &str) -> Result<Option<Hecho>, Fallo> {
        let local = foto(carpeta, base)?;
        let url = format!("{}/{}", self.copias, c.uid);
        let (estado, nube) = self.pedir("GET", &format!("{url}?mask.fieldPaths=huella"), Some(ficha), "", vec![])?;
        let revision = match estado {
            200 => texto(&nube["updateTime"]),
            404 => String::new(),
            _ => return Err(fallo_de_datos(estado, &nube)),
        };
        if estado == 200 {
            if texto(&nube["fields"]["huella"]["stringValue"]) == local.huella {
                return Ok(Some(Hecho::AlDia { huella: local.huella, revision }));
            }
            let cambio_aqui = local.huella != c.huella;
            let cambio_nube = revision != c.revision;
            if cambio_nube || local.vacia {
                let copia = self.descargar(&url, ficha, carpeta)?;
                // Nada que perder en este teléfono: se trae sin preguntar.
                let directo = !cambio_aqui || (local.vacia && c.revision.is_empty());
                return Ok(Some(if directo { Hecho::Bajar { copia, local: local.huella } } else { Hecho::Elegir(copia) }));
            }
        } else if local.vacia {
            return Ok(Some(Hecho::AlDia { huella: local.huella, revision }));
        }
        let condicion = if estado == 404 { "currentDocument.exists=false".into() } else { format!("currentDocument.updateTime={}", codificar(&revision)) };
        let cuerpo = json!({"fields": {
            "datos": {"bytesValue": STANDARD.encode(&local.datos)},
            "huella": {"stringValue": local.huella},
            "clientes": {"integerValue": local.clientes.to_string()},
            "prestamos": {"integerValue": local.prestamos.to_string()},
            "version": {"integerValue": Base::VERSION.to_string()},
        }});
        let (estado, v) = self.pedir("PATCH", &format!("{url}?{condicion}"), Some(ficha), "application/json", cuerpo.to_string().into_bytes())?;
        match (estado, v["error"]["status"].as_str()) {
            (200, _) => Ok(Some(Hecho::AlDia { huella: local.huella, revision: texto(&v["updateTime"]) })),
            (_, Some("FAILED_PRECONDITION" | "ALREADY_EXISTS" | "NOT_FOUND" | "ABORTED")) => Ok(None),
            _ => Err(fallo_de_datos(estado, &v)),
        }
    }

    fn descargar(&self, url: &str, ficha: &str, carpeta: &Path) -> Result<Copia, Fallo> {
        const MAL: &str = "Lo guardado en la nube no se pudo leer.";
        let (estado, v) = self.pedir("GET", url, Some(ficha), "", vec![])?;
        if estado != 200 {
            return Err(fallo_de_datos(estado, &v));
        }
        let campo = &v["fields"];
        let numero = |n: &str| campo[n]["integerValue"].as_str().and_then(|t| t.parse::<i64>().ok()).unwrap_or(0);
        if numero("version") > Base::VERSION {
            return Err(Fallo::Otro("Actualiza la app para usar los datos de tu cuenta.".into()));
        }
        let comprimido = STANDARD.decode(campo["datos"]["bytesValue"].as_str().ok_or_else(|| MAL.to_owned())?).map_err(|_| MAL.to_owned())?;
        let mut datos = vec![];
        flate2::read::GzDecoder::new(&comprimido[..]).take(DESCOMPRIMIDO).read_to_end(&mut datos).map_err(|_| MAL.to_owned())?;
        let archivo = carpeta.join("nube-bajada.db");
        std::fs::write(&archivo, datos).map_err(|e| format!("No se pudo guardar en el teléfono: {e}"))?;
        Ok(Copia { archivo, revision: texto(&v["updateTime"]), clientes: numero("clientes"), prestamos: numero("prestamos") })
    }
}

fn abrir_cuenta(v: &Value, correo: &str) -> Result<Cuenta, Fallo> {
    let c = Cuenta { uid: texto(&v["localId"]), correo: correo.into(), refresco: texto(&v["refreshToken"]), ..Default::default() };
    if c.uid.is_empty() || c.refresco.is_empty() {
        return Err(Fallo::Otro("No se pudo entrar. Prueba otra vez.".into()));
    }
    Ok(c)
}

struct Foto {
    datos: Vec<u8>,
    huella: String,
    clientes: usize,
    prestamos: usize,
    vacia: bool,
}

/// Copia exacta de la base en este momento, comprimida.
fn foto(carpeta: &Path, base: &str) -> Result<Foto, Fallo> {
    let ruta = carpeta.join("nube-subida.db");
    let sacar = || -> Result<Foto, Fallo> {
        Base::abrir(&carpeta.join(base))?.exportar(&ruta)?;
        let leido = |e: std::io::Error| Fallo::Otro(format!("No se pudo preparar la copia: {e}"));
        let bytes = std::fs::read(&ruta).map_err(leido)?;
        let mut gz = flate2::write::GzEncoder::new(vec![], flate2::Compression::best());
        gz.write_all(&bytes).map_err(leido)?;
        let datos = gz.finish().map_err(leido)?;
        if datos.len() > MAXIMO {
            return Err(Fallo::Otro("Tus datos ya no caben en la nube. Guarda una copia en un archivo.".into()));
        }
        // De la copia, no de la base viva: así la huella es de lo que se sube.
        let b = Base::abrir(&ruta)?;
        let (clientes, prestamos) = (b.clientes()?.len(), b.prestamos(Fecha::hoy())?.len());
        let vacia = clientes + prestamos + b.movimientos()?.len() == 0;
        Ok(Foto { datos, huella: b.huella()?, clientes, prestamos, vacia })
    };
    let r = sacar();
    for fin in ["nube-subida.db", "nube-subida.db-wal", "nube-subida.db-shm"] {
        let _ = std::fs::remove_file(carpeta.join(fin));
    }
    r
}

impl Cuenta {
    const ARCHIVO: &'static str = "cuenta.json";

    pub fn leer(carpeta: &Path) -> Option<Self> {
        let v: Value = serde_json::from_slice(&std::fs::read(carpeta.join(Self::ARCHIVO)).ok()?).ok()?;
        let c = Cuenta {
            uid: texto(&v["uid"]),
            correo: texto(&v["correo"]),
            refresco: texto(&v["refresco"]),
            huella: texto(&v["huella"]),
            revision: texto(&v["revision"]),
        };
        (!c.uid.is_empty() && !c.refresco.is_empty()).then_some(c)
    }

    pub fn guardar(&self, carpeta: &Path) -> std::io::Result<()> {
        let v = json!({"uid": self.uid, "correo": self.correo, "refresco": self.refresco, "huella": self.huella, "revision": self.revision});
        let nuevo = carpeta.join("cuenta.nueva");
        std::fs::write(&nuevo, v.to_string())?;
        std::fs::rename(nuevo, carpeta.join(Self::ARCHIVO))
    }

    pub fn borrar(carpeta: &Path) {
        let _ = std::fs::remove_file(carpeta.join(Self::ARCHIVO));
    }
}

fn texto(v: &Value) -> String {
    v.as_str().unwrap_or_default().into()
}

fn codificar(t: &str) -> String {
    t.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

fn fallo_de_datos(estado: u16, v: &Value) -> Fallo {
    match estado {
        401 => Fallo::SesionVencida,
        403 => Fallo::Otro("La nube no dio permiso para guardar.".into()),
        429 => Fallo::Otro("La nube llegó a su límite de hoy. Se guardará más tarde.".into()),
        500.. => Fallo::SinInternet,
        _ => Fallo::Otro(explicar(v)),
    }
}

fn explicar(v: &Value) -> String {
    let codigo = texto(&v["error"]["message"]);
    match codigo.split([' ', ':']).next().unwrap_or("") {
        "EMAIL_EXISTS" => "Ese correo ya tiene cuenta. Elige \"Entrar\".",
        "EMAIL_NOT_FOUND" | "INVALID_PASSWORD" | "INVALID_LOGIN_CREDENTIALS" => "El correo o la contraseña no coinciden.",
        "INVALID_EMAIL" | "MISSING_EMAIL" => "Revisa el correo.",
        "WEAK_PASSWORD" | "MISSING_PASSWORD" | "PASSWORD_DOES_NOT_MEET_REQUIREMENTS" => "La contraseña debe tener 6 letras o números, como mínimo.",
        "TOO_MANY_ATTEMPTS_TRY_LATER" => "Demasiados intentos. Espera unos minutos.",
        "USER_DISABLED" => "Esa cuenta está desactivada.",
        _ => "La nube no respondió bien. Prueba más tarde.",
    }
    .into()
}
