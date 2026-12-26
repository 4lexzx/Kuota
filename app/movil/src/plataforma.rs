//! Lo que solo puede hacer el sistema: abrir WhatsApp, elegir archivos, avisos.

#[cfg(target_os = "android")]
mod interno {
    use jni::objects::{JClass, JObject, JString, JValue};
    use jni::sys::jstring;
    use jni::{JNIEnv, JavaVM};
    use std::path::Path;
    use std::sync::OnceLock;

    struct Actividad(JavaVM, jni::objects::GlobalRef);
    static ACTIVIDAD: OnceLock<std::sync::Mutex<Option<Actividad>>> = OnceLock::new();

    /// Guarda la actividad actual. Android puede crear otra al volver a abrir.
    pub fn iniciar(app: &slint::android::AndroidApp) {
        // SAFETY: android-activity entrega punteros válidos mientras vive la actividad.
        let actividad = unsafe {
            let Ok(vm) = JavaVM::from_raw(app.vm_as_ptr().cast()) else { return };
            let objeto = JObject::from_raw(app.activity_as_ptr().cast());
            let Ok(global) = vm.attach_current_thread_permanently().and_then(|e| e.new_global_ref(objeto)) else { return };
            Actividad(vm, global)
        };
        *ACTIVIDAD.get_or_init(Default::default).lock().unwrap() = Some(actividad);
    }

    fn llamar(metodo: &str, textos: &[&str], bandera: Option<bool>) {
        let guardia = ACTIVIDAD.get_or_init(Default::default).lock().unwrap();
        let Some(Actividad(vm, actividad)) = guardia.as_ref() else { return };
        let Ok(mut env) = vm.attach_current_thread_permanently() else { return };
        let mut paso = || -> jni::errors::Result<()> {
            let cadenas: Vec<JString> = textos.iter().map(|t| env.new_string(t)).collect::<Result<_, _>>()?;
            let mut args: Vec<JValue> = cadenas.iter().map(|c| JValue::Object(c)).collect();
            args.extend(bandera.map(|b| JValue::Bool(b.into())));
            let firma = format!("({}{})V", "Ljava/lang/String;".repeat(textos.len()), if bandera.is_some() { "Z" } else { "" });
            env.call_method(actividad, metodo, firma, &args)?;
            Ok(())
        };
        if paso().is_err() {
            let _ = env.exception_clear();
        }
    }

    pub fn abrir_enlace(url: &str) {
        llamar("abrirEnlace", &[url], None);
    }
    pub fn compartir(texto: &str) {
        llamar("compartir", &[texto], None);
    }
    pub fn guardar_archivo(ruta: &Path, nombre: &str, tipo: &str) {
        llamar("guardarArchivo", &[&ruta.to_string_lossy(), nombre, tipo], None);
    }
    pub fn elegir_archivo() {
        llamar("elegirArchivo", &[], None);
    }
    pub fn entrar_google(cliente: &str) {
        llamar("entrarGoogle", &[cliente], None);
    }
    pub fn avisos(activos: bool) {
        llamar("avisos", &[], Some(activos));
    }
    pub fn instalar(ruta: &Path) {
        llamar("instalar", &[&ruta.to_string_lossy()], None);
    }
    pub fn vibrar() {
        llamar("vibrar", &[], None);
    }
    pub fn sonar(cual: &str) {
        llamar("sonar", &[cual], None);
    }

    fn texto(env: &mut JNIEnv, t: &JString) -> Option<String> {
        if t.is_null() {
            return None;
        }
        env.get_string(t).ok().map(Into::into)
    }

    #[no_mangle]
    extern "system" fn Java_com_lexzx_prestamos_app_Principal_alVolver(_: JNIEnv, _: JClass) {
        crate::control::en_pantalla(|c| c.al_volver());
    }

    #[no_mangle]
    extern "system" fn Java_com_lexzx_prestamos_app_Principal_alElegir(mut env: JNIEnv, _: JClass, ruta: JString) {
        let ruta = texto(&mut env, &ruta);
        crate::control::en_pantalla(move |c| c.archivo_elegido(ruta));
    }

    #[no_mangle]
    extern "system" fn Java_com_lexzx_prestamos_app_Principal_alGuardar(_: JNIEnv, _: JClass, bien: jni::sys::jboolean) {
        crate::control::en_pantalla(move |c| c.archivo_guardado(bien != 0));
    }

    #[no_mangle]
    extern "system" fn Java_com_lexzx_prestamos_app_Principal_alGoogle(mut env: JNIEnv, _: JClass, ficha: JString, fallo: JString) {
        let (ficha, fallo) = (texto(&mut env, &ficha), texto(&mut env, &fallo));
        crate::control::en_pantalla(move |c| c.google_respondio(ficha.ok_or(fallo.unwrap_or_default())));
    }

    #[no_mangle]
    extern "system" fn Java_com_lexzx_prestamos_app_Principal_alInstalar(mut env: JNIEnv, _: JClass, fallo: JString) {
        let fallo = texto(&mut env, &fallo).unwrap_or_default();
        crate::control::en_pantalla(move |c| c.no_se_instalo(&fallo));
    }

    #[no_mangle]
    extern "system" fn Java_com_lexzx_prestamos_app_Aviso_novedad(env: JNIEnv, _: JClass) -> jstring {
        let v = crate::actualizar::nueva().ok().flatten();
        v.and_then(|v| env.new_string(v).ok()).map_or(std::ptr::null_mut(), JString::into_raw)
    }

    static AVISAR: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    /// Se entró tocando «Avisar» en la notificación.
    pub fn pidio_avisar() -> bool {
        AVISAR.swap(false, std::sync::atomic::Ordering::SeqCst)
    }

    #[no_mangle]
    extern "system" fn Java_com_lexzx_prestamos_app_Principal_pedirAvisar(_: JNIEnv, _: JClass) {
        AVISAR.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    #[no_mangle]
    extern "system" fn Java_com_lexzx_prestamos_app_Aviso_porAvisar(mut env: JNIEnv, _: JClass, carpeta: JString) -> jni::sys::jint {
        texto(&mut env, &carpeta).map_or(0, |c| crate::faltan_avisar(Path::new(&c)))
    }

    /// Texto del recordatorio ("título\ncuerpo"), con la app cerrada.
    #[no_mangle]
    extern "system" fn Java_com_lexzx_prestamos_app_Aviso_texto(mut env: JNIEnv, _: JClass, carpeta: JString, repaso: jni::sys::jboolean) -> jstring {
        texto(&mut env, &carpeta)
            .and_then(|c| crate::texto_aviso(Path::new(&c), repaso != 0))
            .and_then(|t| env.new_string(t).ok())
            .map_or(std::ptr::null_mut(), JString::into_raw)
    }
}

#[cfg(not(target_os = "android"))]
mod interno {
    use std::path::Path;
    /// En la PC solo sirve para probar: como si se volviera enseguida.
    pub fn abrir_enlace(url: &str) {
        println!("abrir: {url}");
        crate::control::en_pantalla(|c| c.al_volver());
    }
    pub fn pidio_avisar() -> bool {
        false
    }
    pub fn compartir(texto: &str) {
        println!("compartir: {texto}");
    }
    pub fn guardar_archivo(ruta: &Path, nombre: &str, _: &str) {
        println!("guardar {} como {nombre}", ruta.display());
    }
    pub fn elegir_archivo() {}
    /// En la PC solo sirve para probar: responde como si se eligiera esta cuenta.
    pub fn entrar_google(_: &str) {
        crate::control::en_pantalla(|c| c.google_respondio(Ok("yo@correo.com".into())));
    }
    pub fn avisos(_: bool) {}
    pub fn vibrar() {}
    pub fn instalar(ruta: &Path) {
        println!("instalar {}", ruta.display());
    }
    pub fn sonar(_: &str) {}
}

pub use interno::*;
