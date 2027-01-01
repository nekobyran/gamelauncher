package org.gamelauncher.mustyou;

import android.Manifest;
import android.app.Activity;
import android.content.Intent;
import android.content.pm.ActivityInfo;
import android.content.pm.PackageInfo;
import android.content.pm.PackageManager;
import android.net.Uri;
import android.os.Build;
import android.os.Environment;
import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;
import com.android.apksig.ApkSigner;
import com.android.apksig.ApkVerifier;
import java.io.*;
import java.math.BigInteger;
import java.security.KeyPairGenerator;
import java.security.KeyStore;
import java.security.PrivateKey;
import java.security.cert.X509Certificate;
import java.util.Collections;
import java.util.Date;
import java.util.zip.ZipEntry;
import java.util.zip.ZipFile;
import javax.security.auth.x500.X500Principal;
import org.json.JSONObject;

/** Android SDK boundary of AndroidApkRuntimePackager. No key material crosses JNI. */
public final class DirectApkBridge {
    private static final String ALIAS = "gamelaucher_on_device_apk_packager";

    public static int[] wallpaperPalette(Activity host) {
        android.content.res.Resources resources = host.getResources();
        int[] palette = {
            android.R.color.system_accent1_1000,
            android.R.color.system_accent1_900,
            android.R.color.system_accent1_800,
            android.R.color.system_accent1_700,
            android.R.color.system_accent1_600,
            android.R.color.system_accent1_500,
            android.R.color.system_accent1_400,
            android.R.color.system_accent1_300,
            android.R.color.system_accent1_200,
            android.R.color.system_accent1_100,
            android.R.color.system_accent1_50,
            android.R.color.system_accent1_10,
            android.R.color.system_accent1_0,
            android.R.color.system_accent2_1000,
            android.R.color.system_accent2_900,
            android.R.color.system_accent2_800,
            android.R.color.system_accent2_700,
            android.R.color.system_accent2_600,
            android.R.color.system_accent2_500,
            android.R.color.system_accent2_400,
            android.R.color.system_accent2_300,
            android.R.color.system_accent2_200,
            android.R.color.system_accent2_100,
            android.R.color.system_accent2_50,
            android.R.color.system_accent2_10,
            android.R.color.system_accent2_0,
            android.R.color.system_accent3_1000,
            android.R.color.system_accent3_900,
            android.R.color.system_accent3_800,
            android.R.color.system_accent3_700,
            android.R.color.system_accent3_600,
            android.R.color.system_accent3_500,
            android.R.color.system_accent3_400,
            android.R.color.system_accent3_300,
            android.R.color.system_accent3_200,
            android.R.color.system_accent3_100,
            android.R.color.system_accent3_50,
            android.R.color.system_accent3_10,
            android.R.color.system_accent3_0,
            android.R.color.system_neutral1_1000,
            android.R.color.system_neutral1_900,
            android.R.color.system_neutral1_800,
            android.R.color.system_neutral1_700,
            android.R.color.system_neutral1_600,
            android.R.color.system_neutral1_500,
            android.R.color.system_neutral1_400,
            android.R.color.system_neutral1_300,
            android.R.color.system_neutral1_200,
            android.R.color.system_neutral1_100,
            android.R.color.system_neutral1_50,
            android.R.color.system_neutral1_10,
            android.R.color.system_neutral1_0,
            android.R.color.system_neutral2_1000,
            android.R.color.system_neutral2_900,
            android.R.color.system_neutral2_800,
            android.R.color.system_neutral2_700,
            android.R.color.system_neutral2_600,
            android.R.color.system_neutral2_500,
            android.R.color.system_neutral2_400,
            android.R.color.system_neutral2_300,
            android.R.color.system_neutral2_200,
            android.R.color.system_neutral2_100,
            android.R.color.system_neutral2_50,
            android.R.color.system_neutral2_10,
            android.R.color.system_neutral2_0,
        };
        for (int i = 0; i < palette.length; i++) {
            palette[i] = resources.getColor(palette[i], null);
        }
        return palette;
    }

    public static String perform(Activity host, String operation, String payload) {
        try {
            JSONObject request = new JSONObject(payload);
            Object value;
            switch (operation) {
                case "shell":
                    value = shell(host, request.getString("name"));
                    break;
                case "downloads":
                    value = downloads().getPath();
                    break;
                case "requestBackgroundDownloadPermissions":
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU
                            && host.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS)
                                    != PackageManager.PERMISSION_GRANTED) {
                          host.runOnUiThread(() -> {
                              try {
                                  host.requestPermissions(new String[]{Manifest.permission.POST_NOTIFICATIONS}, 7319);
                              } catch (IllegalStateException | SecurityException error) {
                                  android.util.Log.w("GameLauncher", "Cannot request download notifications", error);
                                  android.widget.Toast.makeText(host, "通知权限未开启，下载仍会在应用内继续。",
                                          android.widget.Toast.LENGTH_LONG).show();
                              }
                          });
                    }
                    value = true;
                    break;
                case "sign":
                    sign(host, request);
                    value = true;
                    break;
                case "install":
                    value = install(host, request.getString("path"));
                    break;
                default:
                    throw new IllegalArgumentException("未知的打包操作 " + operation);
            }
            return new JSONObject().put("value", value).toString();
        } catch (Exception | LinkageError error) {
            String detail = error.toString();
            if (error.getCause() != null) detail += " · " + error.getCause().toString();
            return "{\"error\":" + JSONObject.quote(detail) + "}";
        }
    }

    private static String shell(Activity host, String name) throws Exception {
        if (!name.equals(new File(name).getName()) || !name.endsWith(".apk")) {
            throw new IOException("打包壳文件名无效");
        }
        // The entry belongs to the installed signed launcher, not public storage.
        try (ZipFile base = new ZipFile(host.getApplicationInfo().sourceDir)) {
            ZipEntry entry = base.getEntry("assets/packaging-shell/" + name);
            if (entry == null) return "";
            File parent = new File(host.getFilesDir(), "packaging-shell/bundled");
            if (!parent.isDirectory() && !parent.mkdirs()) throw new IOException("不能创建模板目录");
            File target = new File(parent, name);
            File source = new File(base.getName());
            if (target.isFile() && target.length() == entry.getSize()
                    && target.lastModified() == source.lastModified()) return target.getPath();
            File temp = File.createTempFile("shell-", ".tmp", parent);
            try {
                try (InputStream input = base.getInputStream(entry);
                     FileOutputStream out = new FileOutputStream(temp)) {
                    byte[] buffer = new byte[262144];
                    int count;
                    while ((count = input.read(buffer)) != -1) out.write(buffer, 0, count);
                }
                if (temp.length() != entry.getSize() || !temp.renameTo(target)) {
                    throw new IOException("不能提交完整的打包壳");
                }
                if (!target.setLastModified(source.lastModified())) throw new IOException("不能记录打包壳版本");
            } finally {
                if (temp.exists() && !temp.delete()) throw new IOException("不能清理打包壳临时文件");
            }
            return target.getPath();
        }
    }

    private static File downloads() throws IOException {
        if (Build.VERSION.SDK_INT >= 30 && !Environment.isExternalStorageManager()) {
            throw new IOException("需要先授予所有文件访问权限，才能将 APK 导出到下载目录");
        }
        File parent = Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS).getCanonicalFile();
        File root = new File(parent, "GameLaucherPackages");
        if (!root.equals(root.getCanonicalFile()) || (!root.isDirectory() && !root.mkdirs()) || !root.canWrite()) {
            throw new IOException("无法写入下载目录 GameLaucherPackages");
        }
        return root;
    }

    private static ApkSigner.SignerConfig signer() throws Exception {
        KeyStore keyStore = KeyStore.getInstance("AndroidKeyStore");
        keyStore.load(null);
        if (!keyStore.containsAlias(ALIAS)) {
            KeyPairGenerator generator = KeyPairGenerator.getInstance(KeyProperties.KEY_ALGORITHM_RSA, "AndroidKeyStore");
            long now = System.currentTimeMillis();
            generator.initialize(new KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_SIGN | KeyProperties.PURPOSE_VERIFY)
                    .setDigests(KeyProperties.DIGEST_SHA256, KeyProperties.DIGEST_SHA512)
                    .setSignaturePaddings(KeyProperties.SIGNATURE_PADDING_RSA_PKCS1)
                    .setCertificateSubject(new X500Principal("CN=GameLaucher On Device Packager"))
                    .setCertificateSerialNumber(BigInteger.ONE)
                    .setCertificateNotBefore(new Date(now))
                    .setCertificateNotAfter(new Date(now + 30L * 365 * 86400000))
                    .build());
            generator.generateKeyPair();
            keyStore.load(null);
        }
        PrivateKey key = (PrivateKey) keyStore.getKey(ALIAS, null);
        X509Certificate certificate = (X509Certificate) keyStore.getCertificate(ALIAS);
        return new ApkSigner.SignerConfig.Builder("gamelaucher-on-device", key,
                Collections.singletonList(certificate)).build();
    }

    private static void sign(Activity host, JSONObject info) throws Exception {
        File unsigned = new File(info.getString("unsigned")).getCanonicalFile();
        File signed = new File(info.getString("signed")).getCanonicalFile();
        File workspace = new File(host.getFilesDir(), "packaging-work").getCanonicalFile();
        File job = unsigned.getParentFile();
        if (!workspace.equals(job.getParentFile()) || !job.equals(signed.getParentFile())
                || !unsigned.getName().equals("game.unsigned.apk") || !signed.getName().equals("game.signed.apk")
                || signed.exists() || !unsigned.isFile()) {
            throw new IOException("签名文件必须位于应用打包工作目录");
        }
        String id = info.getString("package");
        if (id.equals(host.getPackageName())) throw new IOException("直装包不能与启动器包名相同");
        PackageManager pm = host.getPackageManager();
        try {
            pm.getPackageInfo(id, 0);
            throw new IOException("该包名已安装，请选择其他包名以避免签名冲突");
        } catch (PackageManager.NameNotFoundException notInstalled) {
            // New application identity.
        }
        int min = info.getInt("minSdk");
        new ApkSigner.Builder(Collections.singletonList(signer()))
                .setInputApk(unsigned).setOutputApk(signed).setMinSdkVersion(min)
                .setV1SigningEnabled(false).setV2SigningEnabled(true)
                .setV3SigningEnabled(true).setV4SigningEnabled(false)
                .setOtherSignersSignaturesPreserved(false).setAlignmentPreserved(false)
                .setLibraryPageAlignmentBytes(16384)
                .setCreatedBy("GameLaucher Android on-device packager").build().sign();
        ApkVerifier.Result declared = new ApkVerifier.Builder(signed)
                .setMinCheckedPlatformVersion(min).build().verify();
        if (!declared.isVerified() || declared.getSignerCertificates().size() != 1) {
            throw new IOException("安装包在声明的 Android 版本范围内验签失败 " + declared.getErrors());
        }
        ApkVerifier.Result v2 = new ApkVerifier.Builder(signed)
                .setMinCheckedPlatformVersion(24).setMaxCheckedPlatformVersion(27).build().verify();
        ApkVerifier.Result v3 = new ApkVerifier.Builder(signed)
                .setMinCheckedPlatformVersion(28).setMaxCheckedPlatformVersion(36).build().verify();
        if (!v2.isVerified() || !v2.isVerifiedUsingV2Scheme() || !v3.isVerified() || !v3.isVerifiedUsingV3Scheme()
                || !declared.getSignerCertificates().equals(v2.getSignerCertificates())
                || !declared.getSignerCertificates().equals(v3.getSignerCertificates())) {
            throw new IOException("Android 签名验证失败 " + v2.getErrors() + " " + v3.getErrors());
        }
        PackageInfo pkg = pm.getPackageArchiveInfo(signed.getPath(), PackageManager.GET_ACTIVITIES|PackageManager.GET_DISABLED_COMPONENTS);
        if (pkg == null || pkg.applicationInfo == null) throw new IOException("系统不能解析签名后的 APK");
        pkg.applicationInfo.sourceDir = pkg.applicationInfo.publicSourceDir = signed.getPath();
        long code = Build.VERSION.SDK_INT >= 28 ? pkg.getLongVersionCode() : pkg.versionCode;
        if (!pkg.packageName.equals(id) || !info.getString("title").equals(pkg.applicationInfo.loadLabel(pm).toString())
                || !info.getString("version").equals(pkg.versionName) || info.getInt("code") != code
                || min != pkg.applicationInfo.minSdkVersion || info.getInt("targetSdk") != pkg.applicationInfo.targetSdkVersion) {
            throw new IOException("安装包身份、版本或 SDK 与请求不符");
        }
        String launcher = info.getString("launcher");
        if (pkg.activities != null) for (ActivityInfo activity : pkg.activities) {
            if (launcher.equals(activity.name) && activity.exported && activity.enabled) return;
        }
        throw new IOException("找不到可用启动组件 " + launcher);
    }

    private static boolean install(Activity host, String filename) throws Exception {
        File apk = new File(filename).getCanonicalFile();
        if (!apk.isFile() || !apk.getName().endsWith(".apk") || !apk.getParentFile().equals(downloads())) {
            throw new IOException("安装包不在下载输出目录");
        }
        Uri uri = new Uri.Builder().scheme("content").authority(host.getPackageName()+".fileProvider")
                .path(apk.getPath()).build();
        Intent view = new Intent(Intent.ACTION_VIEW)
                .setDataAndType(uri, "application/vnd.android.package-archive")
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
        if (view.resolveActivity(host.getPackageManager()) == null) return false;
        host.startActivity(view);
        return true;
    }
}
