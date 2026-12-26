package com.lexzx.prestamos.app;

import android.Manifest;
import android.app.NativeActivity;
import android.content.ActivityNotFoundException;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.media.AudioAttributes;
import android.media.AudioManager;
import android.media.SoundPool;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.view.HapticFeedbackConstants;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;

/** La app está en Rust. Aquí solo va lo que Android no deja hacer sin Java. */
public final class Principal extends NativeActivity {
    static {
        System.loadLibrary("prestamos");
    }

    /** Desde la notificación: abrir la lista para recordarles a los clientes. */
    static final String AVISAR = "com.lexzx.prestamos.app.AVISAR";
    private static final int GUARDAR = 1;
    private static final int ELEGIR = 2;
    private static final int PERMISO = 3;
    private static final long MAXIMO = 64L * 1024 * 1024;
    private String porGuardar;
    private String porInstalar;
    private SoundPool sonidos;
    private int cobro;
    private int listo;

    static native void alVolver();

    static native void pedirAvisar();

    static native void alElegir(String ruta);

    static native void alGuardar(boolean bien);

    static native void alGoogle(String ficha, String fallo);

    static native void alInstalar(String fallo);

    @Override
    protected void onCreate(Bundle estado) {
        // Antes de super: ahí arranca la app, que lo pregunta al empezar.
        if (estado == null && (getIntent().getFlags() & Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) == 0) {
            mirarAvisar(getIntent());
        }
        super.onCreate(estado);
        if (estado != null) {
            porGuardar = estado.getString("porGuardar");
            porInstalar = estado.getString("porInstalar");
        }
        // Con el volumen multimedia: hay quien tiene las notificaciones en cero.
        sonidos = new SoundPool.Builder().setMaxStreams(2).setAudioAttributes(new AudioAttributes.Builder()
                .setUsage(AudioAttributes.USAGE_GAME)
                .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION).build()).build();
        cobro = sonidos.load(this, R.raw.cobro, 1);
        listo = sonidos.load(this, R.raw.listo, 1);
    }

    @Override
    protected void onSaveInstanceState(Bundle estado) {
        super.onSaveInstanceState(estado);
        estado.putString("porGuardar", porGuardar);
        estado.putString("porInstalar", porInstalar);
    }

    private static void mirarAvisar(Intent i) {
        if (AVISAR.equals(i.getAction())) {
            pedirAvisar();
        }
    }

    @Override
    protected void onNewIntent(Intent i) {
        super.onNewIntent(i);
        mirarAvisar(i);
    }

    @Override
    protected void onResume() {
        super.onResume();
        Aviso.quitar(this);
        alVolver();
    }

    void abrirEnlace(String url) {
        abrir(new Intent(Intent.ACTION_VIEW, Uri.parse(url)));
    }

    void compartir(String texto) {
        Intent i = new Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, texto);
        abrir(Intent.createChooser(i, null));
    }

    private void abrir(Intent i) {
        runOnUiThread(() -> {
            try {
                startActivity(i);
            } catch (ActivityNotFoundException e) {
                android.widget.Toast.makeText(this, "No hay una app para abrir esto", android.widget.Toast.LENGTH_LONG).show();
            }
        });
    }

    void guardarArchivo(String ruta, String nombre, String tipo) {
        porGuardar = ruta;
        Intent i = new Intent(Intent.ACTION_CREATE_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE)
                .setType(tipo).putExtra(Intent.EXTRA_TITLE, nombre);
        pedir(i, GUARDAR);
    }

    void elegirArchivo() {
        // Abre en Descargas y deja elegir solo lo que puede ser una copia.
        Uri descargas = Uri.parse("content://com.android.providers.downloads.documents/document/downloads");
        pedir(new Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*")
                .putExtra(Intent.EXTRA_MIME_TYPES, new String[] {"application/json", "application/octet-stream",
                        "application/x-sqlite3", "application/vnd.sqlite3", "text/plain"})
                .putExtra("android.provider.extra.INITIAL_URI", descargas), ELEGIR);
    }

    void instalar(String ruta) {
        if (!getPackageManager().canRequestPackageInstalls()) {
            // La primera vez Android pide permitir que esta app instale sus versiones nuevas.
            porInstalar = ruta;
            pedir(new Intent(android.provider.Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                    Uri.parse("package:" + getPackageName())), PERMISO);
            return;
        }
        new Thread(() -> {
            try {
                Instalar.empezar(this, ruta);
            } catch (java.io.IOException | RuntimeException e) {
                alInstalar("fallo");
            }
        }).start();
    }

    void entrarGoogle(String cliente) {
        if (Build.VERSION.SDK_INT < 34) {
            alGoogle(null, "viejo");
            return;
        }
        runOnUiThread(() -> {
            try {
                Google.pedir(this, cliente);
            } catch (RuntimeException e) {
                alGoogle(null, e.toString());
            }
        });
    }

    @SuppressWarnings("deprecation")
    private void pedir(Intent i, int codigo) {
        runOnUiThread(() -> {
            try {
                startActivityForResult(i, codigo);
            } catch (ActivityNotFoundException e) {
                if (codigo == PERMISO) {
                    alInstalar("fallo");
                    return;
                }
                alGuardar(false);
            }
        });
    }

    @Override
    @SuppressWarnings("deprecation")
    protected void onActivityResult(int codigo, int resultado, Intent datos) {
        super.onActivityResult(codigo, resultado, datos);
        if (codigo == PERMISO) {
            if (porInstalar != null && getPackageManager().canRequestPackageInstalls()) {
                instalar(porInstalar);
            } else {
                alInstalar("permiso");
            }
            porInstalar = null;
            return;
        }
        if (resultado != RESULT_OK || datos == null || datos.getData() == null) {
            return;
        }
        Uri uri = datos.getData();
        String origen = porGuardar;
        // Fuera del hilo principal: el archivo puede venir de la nube.
        new Thread(() -> {
            if (codigo == GUARDAR && origen != null) {
                File f = new File(origen);
                boolean bien = false;
                try (InputStream de = new FileInputStream(f);
                        OutputStream a = getContentResolver().openOutputStream(uri, "wt")) {
                    copiar(de, a);
                    bien = true;
                } catch (Exception e) {
                    // `bien` queda en falso y la app lo cuenta.
                }
                f.delete();
                alGuardar(bien);
            } else if (codigo == ELEGIR) {
                File f = new File(getCacheDir(), "elegido.dat");
                String ruta = null;
                try (InputStream de = getContentResolver().openInputStream(uri);
                        OutputStream a = new FileOutputStream(f)) {
                    copiar(de, a);
                    ruta = f.getPath();
                } catch (Exception e) {
                    f.delete();
                }
                alElegir(ruta);
            }
        }).start();
    }

    private static void copiar(InputStream de, OutputStream a) throws java.io.IOException {
        byte[] trozo = new byte[65536];
        long total = 0;
        for (int n; (n = de.read(trozo)) > 0; ) {
            total += n;
            if (total > MAXIMO) {
                throw new java.io.IOException("archivo demasiado grande");
            }
            a.write(trozo, 0, n);
        }
    }

    void avisos(boolean activos) {
        runOnUiThread(() -> {
            Aviso.activar(this, activos);
            if (activos && Build.VERSION.SDK_INT >= 33
                    && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
                requestPermissions(new String[] {Manifest.permission.POST_NOTIFICATIONS}, 0);
            }
        });
    }

    @Override
    protected void onDestroy() {
        sonidos.release();
        super.onDestroy();
    }

    void sonar(String cual) {
        // Ese volumen no respeta el modo silencio, así que se mira aparte.
        if (getSystemService(AudioManager.class).getRingerMode() == AudioManager.RINGER_MODE_NORMAL) {
            sonidos.play("cobro".equals(cual) ? cobro : listo, 1, 1, 1, 0, 1);
        }
    }

    void vibrar() {
        int tipo = Build.VERSION.SDK_INT >= 30 ? HapticFeedbackConstants.CONFIRM : HapticFeedbackConstants.VIRTUAL_KEY;
        runOnUiThread(() -> getWindow().getDecorView().performHapticFeedback(tipo));
    }
}
