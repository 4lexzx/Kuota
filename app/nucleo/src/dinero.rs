//! Dinero en céntimos: conversión, lectura de lo que se escribe y formato.

/// `Math.round` de JavaScript: las mitades suben (-2.5 da -2).
pub fn redondear(x: f64) -> f64 {
    if !x.is_finite() || x.abs() >= 4_503_599_627_370_496.0 {
        return x;
    }
    let piso = x.floor();
    if x - piso >= 0.5 { piso + 1.0 } else { piso }
}

/// Soles a céntimos. 55.50 -> 5550
pub fn a_centimos(soles: f64) -> i64 {
    if !soles.is_finite() {
        return 0;
    }
    redondear((soles + f64::EPSILON) * 100.0) as i64
}

/// Céntimos a soles, solo para guardar en la base (columnas REAL).
pub fn a_soles(centimos: i64) -> f64 {
    centimos as f64 / 100.0
}

/// "S/ 1,234.50"
pub fn formatear(centimos: i64) -> String {
    let signo = if centimos < 0 { "-" } else { "" };
    format!("{signo}S/ {}", sin_simbolo(centimos.abs()))
}

/// "1,234.50" (sin símbolo ni signo negativo especial).
pub fn sin_simbolo(centimos: i64) -> String {
    let signo = if centimos < 0 { "-" } else { "" };
    let abs = centimos.unsigned_abs();
    format!("{signo}{}.{:02}", miles(abs / 100), abs % 100)
}

fn miles(n: u64) -> String {
    let digitos = n.to_string();
    let mut salida = String::with_capacity(digitos.len() + digitos.len() / 3);
    for (i, c) in digitos.chars().enumerate() {
        if i > 0 && (digitos.len() - i) % 3 == 0 {
            salida.push(',');
        }
        salida.push(c);
    }
    salida
}

/// Texto editable para un formulario: "1234.50", o "1234" si es exacto.
pub fn editable(centimos: i64) -> String {
    if centimos % 100 == 0 {
        (centimos / 100).to_string()
    } else {
        format!("{}.{:02}", centimos / 100, (centimos % 100).abs())
    }
}

/// Lee un monto escrito a mano. Acepta coma o punto: "1,200.50", "s/ 80".
/// Devuelve `None` si no hay un número claro.
pub fn leer_soles(texto: &str) -> Option<f64> {
    let mut t: String = texto
        .chars()
        .filter(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | '-'))
        .collect();
    match (t.rfind('.'), t.rfind(',')) {
        (Some(punto), Some(coma)) if coma > punto => {
            t = t.replace('.', "").replacen(',', ".", 1);
        }
        (Some(_), Some(_)) => t = t.replace(',', ""),
        (None, Some(_)) => t = t.replacen(',', ".", 1),
        _ => {}
    }
    if t.is_empty() {
        return None;
    }
    t.parse::<f64>().ok().filter(|n| n.is_finite())
}

pub fn leer_centimos(texto: &str) -> Option<i64> {
    leer_soles(texto).map(a_centimos)
}

/// "7.14%", sin ceros de más: "20%".
pub fn porcentaje(valor: f64) -> String {
    let mut t = format!("{:.2}", redondear(valor * 100.0) / 100.0);
    while t.ends_with('0') {
        t.pop();
    }
    if t.ends_with('.') {
        t.pop();
    }
    t + "%"
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn formato_y_lectura() {
        assert_eq!(formatear(123_456_750), "S/ 1,234,567.50");
        assert_eq!(formatear(-5), "-S/ 0.05");
        assert_eq!(leer_centimos("s/ 1,200.50"), Some(120_050));
        assert_eq!(leer_centimos("1.200,50"), Some(120_050));
        assert_eq!(leer_centimos("80,5"), Some(8_050));
        assert_eq!(leer_centimos(""), None);
        assert_eq!(leer_centimos("abc"), None);
        assert_eq!(porcentaje(50.0 / 7.0), "7.14%");
        assert_eq!(porcentaje(20.0), "20%");
        assert_eq!(editable(120_000), "1200");
    }
}
