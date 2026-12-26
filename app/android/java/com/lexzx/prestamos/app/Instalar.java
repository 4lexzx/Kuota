package com.lexzx.prestamos.app;

import android.app.Activity;
import android.app.PendingIntent;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageInstaller;
import android.os.Build;
import java.io.File;
import java.io.FileInputStream;
import java.io.InputStream;
import java.io.OutputStream;

/** Pone la versión nueva encima de esta. Android pide confirmarlo y conserva los datos. */
public final class Instalar extends BroadcastReceiver {
    static void empezar(Activity a, String ruta) throws java.io.IOException {
        PackageInstaller instalador = a.getPackageManager().getPackageInstaller();
        PackageInstaller.SessionParams p = new PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL);
        p.setAppPackageName(a.getPackageName());
        File f = new File(ruta);
        p.setSize(f.length());
        int id = instalador.createSession(p);
        try (PackageInstaller.Session s = instalador.openSession(id)) {
            try (InputStream de = new FileInputStream(f); OutputStream o = s.openWrite("kuota", 0, f.length())) {
                byte[] trozo = new byte[65536];
                for (int n; (n = de.read(trozo)) > 0; ) {
                    o.write(trozo, 0, n);
                }
                s.fsync(o);
            }
            // Android completa este aviso con el resultado, por eso debe poder cambiarlo.
            int banderas = PendingIntent.FLAG_UPDATE_CURRENT | (Build.VERSION.SDK_INT >= 31 ? PendingIntent.FLAG_MUTABLE : 0);
            s.commit(PendingIntent.getBroadcast(a, id, new Intent(a, Instalar.class), banderas).getIntentSender());
        }
    }

    @Override
    @SuppressWarnings("deprecation")
    public void onReceive(Context c, Intent i) {
        int estado = i.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE);
        if (estado == PackageInstaller.STATUS_PENDING_USER_ACTION) {
            Intent confirmar = i.getParcelableExtra(Intent.EXTRA_INTENT);
            if (confirmar != null) {
                c.startActivity(confirmar.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
                return;
            }
        }
        if (estado != PackageInstaller.STATUS_SUCCESS) {
            Principal.alInstalar(estado == PackageInstaller.STATUS_FAILURE_ABORTED ? "cancelado" : "fallo");
        }
    }
}
