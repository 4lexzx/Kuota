//! La misma app en una ventana de escritorio, para diseñar sin teléfono:
//! `cargo run -p prestamos [carpeta-de-datos]`

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let carpeta = std::env::args_os().nth(1).unwrap_or_else(|| "target/datos-de-prueba".into());
    std::fs::create_dir_all(&carpeta)?;
    prestamos::ejecutar(carpeta.as_ref())?;
    Ok(())
}
