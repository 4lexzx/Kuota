#[path = "../pruebas/descargas_falsas.rs"]
mod descargas_falsas;

use prestamos::actualizar::{descargar, limpiar, nueva};

#[test]
fn encuentra_descarga_y_limpia() {
    assert_eq!(nueva(), Ok(None), "sin sitio no busca");
    std::env::set_var("KUOTA_DESCARGAS", descargas_falsas::abrir());
    assert_eq!(nueva(), Ok(Some("99.0.0".into())));

    let dir = std::env::temp_dir().join(format!("kuota-actualizar-{}", std::process::id()));
    let mut avance = vec![];
    let apk = descargar(&dir, "99.0.0", |p| avance.push(p)).unwrap();
    assert_eq!(std::fs::metadata(&apk).unwrap().len(), descargas_falsas::APK as u64);
    assert!(avance.last() == Some(&100) && avance.is_sorted());
    // La segunda vez ya la tiene.
    assert_eq!(descargar(&dir, "99.0.0", |_| panic!("la bajó otra vez")), Some(apk.clone()));

    // Una descarga cortada no se da por buena, y una versión rara no se pide.
    assert_eq!(descargar(&dir, "98.0.0", |_| ()), None);
    assert_eq!(descargar(&dir, "../x", |_| ()), None);

    let vieja = apk.with_file_name("0.0.1.apk");
    std::fs::write(&vieja, "").unwrap();
    limpiar(&dir);
    assert!(apk.exists() && !vieja.exists());
    assert_eq!(std::fs::read_dir(apk.parent().unwrap()).unwrap().count(), 1);
    std::fs::remove_dir_all(&dir).unwrap();
}
