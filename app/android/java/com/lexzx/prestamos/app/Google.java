package com.lexzx.prestamos.app;

import android.annotation.TargetApi;
import android.app.Activity;
import android.credentials.Credential;
import android.credentials.CredentialManager;
import android.credentials.CredentialOption;
import android.credentials.GetCredentialException;
import android.credentials.GetCredentialRequest;
import android.credentials.GetCredentialResponse;
import android.os.Bundle;
import android.os.OutcomeReceiver;

/**
 * "Continuar con Google" con el selector de cuentas del propio Android (14 o más).
 * Los nombres son los de la biblioteca oficial `googleid`, para no cargarla entera.
 */
@TargetApi(34)
final class Google {
    private static final String G = "com.google.android.libraries.identity.googleid.";
    private static final String X = "androidx.credentials.";

    private Google() {}

    static void pedir(Activity a, String cliente) {
        CredentialManager m = a.getSystemService(CredentialManager.class);
        if (m == null) {
            Principal.alGoogle(null, "viejo");
            return;
        }
        Bundle b = new Bundle();
        b.putString(G + "siwg.BUNDLE_KEY_SERVER_CLIENT_ID", cliente);
        b.putString(G + "siwg.BUNDLE_KEY_NONCE", null);
        b.putString(G + "siwg.BUNDLE_KEY_HOSTED_DOMAIN_FILTER", null);
        b.putBoolean(G + "siwg.BUNDLE_KEY_AUTO_SELECT_ENABLED", true);
        b.putString(G + "BUNDLE_KEY_GOOGLE_ID_TOKEN_SUBTYPE", G + "TYPE_GOOGLE_ID_TOKEN_SIWG_CREDENTIAL");
        b.putBoolean(X + "BUNDLE_KEY_IS_AUTO_SELECT_ALLOWED", true);
        b.putInt(X + "BUNDLE_KEY_TYPE_PRIORITY_VALUE", 2000);
        Bundle general = new Bundle();
        general.putBoolean(X + "BUNDLE_KEY_PREFER_IDENTITY_DOC_UI", false);
        general.putBoolean(X + "BUNDLE_KEY_PREFER_IMMEDIATELY_AVAILABLE_CREDENTIALS", false);
        general.putParcelable(X + "BUNDLE_KEY_PREFER_UI_BRANDING_COMPONENT_NAME", null);
        GetCredentialRequest pedido = new GetCredentialRequest.Builder(general)
                .addCredentialOption(new CredentialOption.Builder(G + "TYPE_GOOGLE_ID_TOKEN_CREDENTIAL", b, new Bundle(b))
                        .setIsSystemProviderRequired(true).build())
                .build();
        m.getCredential(a, pedido, null, a.getMainExecutor(), new OutcomeReceiver<GetCredentialResponse, GetCredentialException>() {
            @Override
            public void onResult(GetCredentialResponse r) {
                Credential c = r.getCredential();
                String ficha = c.getData().getString(G + "BUNDLE_KEY_ID_TOKEN");
                Principal.alGoogle(ficha, ficha == null ? c.getType() : null);
            }

            @Override
            public void onError(GetCredentialException e) {
                String t = e.getType();
                android.util.Log.w("Prestamos", "Google: " + t + ": " + e.getMessage());
                Principal.alGoogle(null, GetCredentialException.TYPE_USER_CANCELED.equals(t) ? "cancelado"
                        : GetCredentialException.TYPE_NO_CREDENTIAL.equals(t) ? "sin-cuenta" : t);
            }
        });
    }
}
