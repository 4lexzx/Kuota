package com.lexzx.prestamos.app;

import android.app.AlarmManager;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.media.AudioAttributes;
import android.net.Uri;
import java.util.Calendar;

/**
 * Recordatorios de cobro, también con la app cerrada. El primero abre el día;
 * los demás solo salen si algo sigue sin cobrar. El texto lo hace Rust.
 */
public final class Aviso extends BroadcastReceiver {
    private static final String MOSTRAR = "com.lexzx.prestamos.app.MOSTRAR";
    private static final String CANAL = "recordatorios-tono";
    /** Minutos desde medianoche: 7:30, 11:00, 16:00 y 20:00. */
    private static final int[] HORAS = {450, 660, 960, 1200};

    static native String texto(String carpeta, boolean repaso);

    /** Cuántos clientes de hoy faltan avisar por WhatsApp; 0 si no se pidió. */
    static native int porAvisar(String carpeta);

    /** La versión publicada, si es más nueva que esta. */
    static native String novedad();

    private static SharedPreferences memoria(Context c) {
        return c.getSharedPreferences("avisos", Context.MODE_PRIVATE);
    }

    static void activar(Context c, boolean activos) {
        memoria(c).edit().putBoolean("activos", activos).apply();
        programar(c, activos);
    }

    private static void programar(Context c, boolean activos) {
        AlarmManager reloj = c.getSystemService(AlarmManager.class);
        PendingIntent p = PendingIntent.getBroadcast(c, 0, new Intent(c, Aviso.class).setAction(MOSTRAR),
                PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
        if (!activos) {
            reloj.cancel(p);
            return;
        }
        Calendar hora = Calendar.getInstance();
        int ahora = hora.get(Calendar.HOUR_OF_DAY) * 60 + hora.get(Calendar.MINUTE);
        int toca = HORAS[0];
        boolean manana = true;
        for (int h : HORAS) {
            if (h > ahora) {
                toca = h;
                manana = false;
                break;
            }
        }
        if (manana) {
            hora.add(Calendar.DAY_OF_YEAR, 1);
        }
        hora.set(Calendar.HOUR_OF_DAY, toca / 60);
        hora.set(Calendar.MINUTE, toca % 60);
        hora.set(Calendar.SECOND, 0);
        reloj.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, hora.getTimeInMillis(), p);
    }

    @Override
    public void onReceive(Context c, Intent i) {
        if (!memoria(c).getBoolean("activos", false)) {
            return;
        }
        programar(c, true);
        if (!MOSTRAR.equals(i.getAction())) {
            return;
        }
        PendingResult fin = goAsync();
        new Thread(() -> {
            try {
                System.loadLibrary("prestamos");
                boolean repaso = Calendar.getInstance().get(Calendar.HOUR_OF_DAY) >= 10;
                String t = texto(c.getFilesDir().getPath(), repaso);
                if (t != null) {
                    mostrar(c, t, porAvisar(c.getFilesDir().getPath()));
                } else {
                    quitar(c);
                }
                buscarVersion(c);
            } finally {
                fin.finish();
            }
        }).start();
    }

    static void quitar(Context c) {
        NotificationManager m = c.getSystemService(NotificationManager.class);
        m.cancel(1);
        m.cancel(2);
    }

    /** Mira una vez al día, y de cada versión avisa una sola vez. */
    private static void buscarVersion(Context c) {
        long hoy = System.currentTimeMillis() / 86400000L;
        if (memoria(c).getLong("mirado", 0) == hoy) {
            return;
        }
        String v = novedad();
        memoria(c).edit().putLong("mirado", hoy).apply();
        if (v == null || v.equals(memoria(c).getString("avisada", null))) {
            return;
        }
        memoria(c).edit().putString("avisada", v).apply();
        NotificationManager m = c.getSystemService(NotificationManager.class);
        m.createNotificationChannel(new NotificationChannel("versiones", "Versiones nuevas", NotificationManager.IMPORTANCE_DEFAULT));
        m.notify(2, new Notification.Builder(c, "versiones")
                .setSmallIcon(R.drawable.marca_blanca)
                .setColor(0xFF0A7F55)
                .setContentTitle("Hay una versión nueva de Kuota")
                .setContentText("Toca para actualizar. Tus datos se quedan como están.")
                .setContentIntent(PendingIntent.getActivity(c, 0, new Intent(c, Principal.class), PendingIntent.FLAG_IMMUTABLE))
                .setAutoCancel(true)
                .build());
    }

    private static void mostrar(Context c, String t, int porAvisar) {
        int corte = t.indexOf('\n');
        NotificationManager m = c.getSystemService(NotificationManager.class);
        // Un canal ya creado no puede cambiar de sonido: se usa otro y se borran los de antes.
        m.deleteNotificationChannel("cobros");
        m.deleteNotificationChannel("recordatorios");
        NotificationChannel canal = new NotificationChannel(CANAL, "Recordatorios de cobro", NotificationManager.IMPORTANCE_HIGH);
        canal.setSound(Uri.parse("android.resource://" + c.getPackageName() + "/" + R.raw.aviso),
                new AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_NOTIFICATION).build());
        canal.enableVibration(true);
        m.createNotificationChannel(canal);
        PendingIntent abrir = PendingIntent.getActivity(c, 0, new Intent(c, Principal.class), PendingIntent.FLAG_IMMUTABLE);
        String cuerpo = t.substring(corte + 1);
        Notification.Builder n = new Notification.Builder(c, CANAL)
                .setSmallIcon(R.drawable.marca_blanca)
                .setColor(0xFF0A7F55)
                .setContentTitle(t.substring(0, corte))
                .setContentText(cuerpo.replace("\n", " · "))
                .setStyle(new Notification.BigTextStyle().bigText(cuerpo))
                .setContentIntent(abrir)
                .setAutoCancel(true);
        if (porAvisar > 0) {
            PendingIntent avisar = PendingIntent.getActivity(c, 1,
                    new Intent(c, Principal.class).setAction(Principal.AVISAR), PendingIntent.FLAG_IMMUTABLE);
            n.addAction(new Notification.Action.Builder(null,
                    porAvisar == 1 ? "Avisar a 1 cliente" : "Avisar a " + porAvisar + " clientes", avisar).build());
        }
        m.notify(1, n.build());
    }
}
