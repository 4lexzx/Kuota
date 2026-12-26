//! Hace de página de descargas de GitHub: ofrece la 99.0.0.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;

pub const APK: usize = 300_000;

pub fn abrir() -> String {
    let oye = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", oye.local_addr().unwrap());
    std::thread::spawn(move || {
        for s in oye.incoming().flatten() {
            let mut lee = BufReader::new(s);
            let mut primera = String::new();
            let _ = lee.read_line(&mut primera);
            let mut l = String::new();
            while lee.read_line(&mut l).is_ok_and(|n| n > 2) {
                l.clear();
            }
            let mut s = lee.into_inner();
            if primera.contains("/latest") {
                let _ = s.write_all(b"HTTP/1.1 302 Found\r\nLocation: /4lexzx/Kuota/releases/tag/v99.0.0\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            } else if primera.contains("/download/v99.0.0/Kuota.apk") {
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {APK}\r\nConnection: close\r\n\r\n");
                for _ in 0..APK / 1000 {
                    let _ = s.write_all(&[7; 1000]);
                }
            } else {
                // Promete más de lo que manda.
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 50\r\nConnection: close\r\n\r\ncortado");
            }
        }
    });
    url
}
