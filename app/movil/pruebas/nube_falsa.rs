//! Imita lo justo de Firebase para probar sin internet ni datos reales.
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub struct Estado {
    pub cuentas: HashMap<String, String>,
    pub copias: HashMap<String, Value>,
    pub reloj: u32,
    pub subidas: u32,
}

pub fn abrir() -> (String, Arc<Mutex<Estado>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let estado = Arc::new(Mutex::new(Estado::default()));
    let e = estado.clone();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let mut s = s.unwrap();
            let mut r = BufReader::new(s.try_clone().unwrap());
            let mut linea = String::new();
            r.read_line(&mut linea).unwrap();
            let (mut largo, mut ficha) = (0, String::new());
            loop {
                let mut h = String::new();
                r.read_line(&mut h).unwrap();
                let h = h.trim_end();
                if h.is_empty() {
                    break;
                }
                let (n, v) = h.split_once(": ").unwrap();
                match n.to_lowercase().as_str() {
                    "content-length" => largo = v.parse().unwrap(),
                    "authorization" => ficha = v.replace("Bearer ficha-", ""),
                    _ => {}
                }
            }
            let mut cuerpo = vec![0; largo];
            r.read_exact(&mut cuerpo).unwrap();
            let mut p = linea.split(' ');
            let (codigo, v) = responder(&mut e.lock().unwrap(), p.next().unwrap(), p.next().unwrap(), &ficha, &cuerpo);
            let t = v.to_string();
            let _ = write!(s, "HTTP/1.1 {codigo} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{t}", t.len());
        }
    });
    (url, estado)
}

fn error(codigo: u16, estado: &str) -> (u16, Value) {
    (codigo, json!({"error": {"message": estado, "status": estado}}))
}

fn responder(e: &mut Estado, metodo: &str, ruta: &str, ficha: &str, cuerpo: &[u8]) -> (u16, Value) {
    let (camino, consulta) = ruta.split_once('?').unwrap_or((ruta, ""));
    if let Some(accion) = camino.strip_prefix("/accounts:") {
        let v: Value = serde_json::from_slice(cuerpo).unwrap();
        if accion == "signInWithIdp" {
            // En la prueba, la ficha de Google es el propio correo.
            let datos = v["postBody"].as_str().unwrap().replace("%40", "@");
            let correo = datos.strip_prefix("id_token=").unwrap().strip_suffix("&providerId=google.com").unwrap();
            if !correo.contains('@') {
                return error(400, "INVALID_IDP_RESPONSE : ficha mala");
            }
            let uid = correo.replace(['@', '.'], "_");
            return (200, json!({"localId": uid, "refreshToken": uid, "idToken": "x", "email": correo}));
        }
        let (correo, clave) = (v["email"].as_str().unwrap().to_owned(), v["password"].as_str().unwrap_or("").to_owned());
        match accion {
            "signUp" if e.cuentas.contains_key(&correo) => return error(400, "EMAIL_EXISTS"),
            "signUp" if clave.len() < 6 => return error(400, "WEAK_PASSWORD : corta"),
            "signUp" => drop(e.cuentas.insert(correo.clone(), clave)),
            "signInWithPassword" if e.cuentas.get(&correo) != Some(&clave) => return error(400, "INVALID_LOGIN_CREDENTIALS"),
            _ => {}
        }
        let uid = correo.replace(['@', '.'], "_");
        return (200, json!({"localId": uid, "refreshToken": uid, "idToken": "x"}));
    }
    if camino == "/token" {
        let uid = String::from_utf8_lossy(cuerpo).rsplit('=').next().unwrap().to_owned();
        return (200, json!({"id_token": format!("ficha-{uid}")}));
    }
    let uid = camino.strip_prefix("/copias/").unwrap();
    if uid != ficha {
        return error(403, "PERMISSION_DENIED");
    }
    let ahora = e.copias.get(uid).cloned();
    if metodo == "GET" {
        return ahora.map_or_else(|| error(404, "NOT_FOUND"), |v| (200, v));
    }
    let bien = match (&ahora, consulta.split_once('=').unwrap()) {
        (None, ("currentDocument.exists", "false")) => true,
        (Some(v), ("currentDocument.updateTime", t)) => v["updateTime"] == t.replace("%3A", ":"),
        _ => false,
    };
    if !bien {
        return error(400, "FAILED_PRECONDITION");
    }
    e.reloj += 1;
    e.subidas += 1;
    let mut v: Value = serde_json::from_slice(cuerpo).unwrap();
    v["updateTime"] = json!(format!("2026-12-26T15:{:02}:{:02}.5Z", e.reloj / 60, e.reloj % 60));
    e.copias.insert(uid.into(), v.clone());
    (200, v)
}
