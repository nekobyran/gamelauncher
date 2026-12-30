package org.gamelauncher.mustyou;

import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.security.GeneralSecurityException;
import java.security.KeyStore;
import java.util.Arrays;
import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;
import org.github.gamelauncher.app.ScreenTranslationLocalOcr;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/** The same offline OCR and AndroidKeyStore policy as the Flutter launcher.
 * Rust owns profile storage. No camera, files, or remote services are used here.
 */
public final class TranslationBridge {
    private static final String STORE = "AndroidKeyStore";
    private static final String KEY = "gamelaucher.screen_translation.aes_gcm.v1";
    private static final int TAG_BITS = 128;
    private static final byte VERSION = 1;

    private TranslationBridge() {}

    private static synchronized SecretKey getKey(String alias, boolean create) throws Exception {
        KeyStore store = KeyStore.getInstance(STORE);
        store.load(null);
        SecretKey key = (SecretKey) store.getKey(alias, null);
        if (key != null) return key;
        if (!create) throw new GeneralSecurityException("Missing device key");
        KeyGenerator generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, STORE);
        generator.init(new KeyGenParameterSpec.Builder(alias,
                KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build());
        return generator.generateKey();
    }

    public static byte[] credential(String profile, byte[] input, boolean encrypt) throws Exception {
        return credentialWithKey(KEY, profile, input, encrypt);
    }

    public static byte[] workbenchCredential(String profile, byte[] input, boolean encrypt) throws Exception {
        return credentialWithKey("gamelaucher.ai_workbench.aes_gcm.v1", profile, input, encrypt);
    }

    private static byte[] credentialWithKey(String alias, String profile, byte[] input, boolean encrypt)
            throws Exception {
        Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
        byte[] context = profile.getBytes(StandardCharsets.UTF_8);
        if (encrypt) {
            try {
                cipher.init(Cipher.ENCRYPT_MODE, getKey(alias, true));
                cipher.updateAAD(context);
                byte[] encrypted = cipher.doFinal(input);
                byte[] iv = cipher.getIV();
                return ByteBuffer.allocate(2 + iv.length + encrypted.length)
                        .put(VERSION).put((byte) iv.length).put(iv).put(encrypted).array();
            } finally {
                Arrays.fill(input, (byte) 0);
            }
        }
        ByteBuffer envelope = ByteBuffer.wrap(input);
        if (envelope.remaining() < 2 || envelope.get() != VERSION) {
            throw new GeneralSecurityException("Invalid credential format");
        }
        int ivSize = envelope.get() & 255;
        if (ivSize != 12 || envelope.remaining() < ivSize + TAG_BITS / 8) {
            throw new GeneralSecurityException("Invalid credential length");
        }
        byte[] iv = new byte[ivSize];
        envelope.get(iv);
        cipher.init(Cipher.DECRYPT_MODE, getKey(alias, false), new GCMParameterSpec(TAG_BITS, iv));
        cipher.updateAAD(context);
        return cipher.doFinal(input, envelope.position(), envelope.remaining());
    }

    public static String recognize(byte[] jpeg, String language) throws JSONException {
        JSONObject result = new JSONObject();
        try {
            ScreenTranslationLocalOcr.Result output =
                    ScreenTranslationLocalOcr.recognizeJpeg(jpeg, language, 32);
            JSONArray regions = new JSONArray();
            for (ScreenTranslationLocalOcr.Region region : output.regions) {
                regions.put(new JSONObject()
                        .put("x", (double) region.x / output.imageWidth)
                        .put("y", (double) region.y / output.imageHeight)
                        .put("width", (double) region.width / output.imageWidth)
                        .put("height", (double) region.height / output.imageHeight)
                        .put("text", region.text)
                        .put("confidence", region.confidence));
            }
            result.put("engine", output.engine);
            result.put("language", output.script);
            result.put("regions", regions);
        } catch (ScreenTranslationLocalOcr.LocalOcrException error) {
            result.put("error", error.code);
        }
        return result.toString();
    }
}
