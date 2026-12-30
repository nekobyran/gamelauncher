package org.rustui.gallery;

import android.app.NativeActivity;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.content.res.Configuration;
import android.content.pm.PackageInfo;
import android.content.pm.PackageManager;
import android.database.Cursor;
import android.graphics.Bitmap;
import android.graphics.Insets;
import android.graphics.PixelFormat;
import android.graphics.Rect;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Environment;
import android.provider.DocumentsContract;
import android.provider.Settings;
import android.text.InputType;
import android.text.Selection;
import android.text.SpannableStringBuilder;
import android.view.KeyEvent;
import android.view.Gravity;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewTreeObserver;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.view.WindowManager;
import android.view.accessibility.AccessibilityEvent;
import android.view.accessibility.AccessibilityManager;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.accessibility.AccessibilityNodeProvider;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;
import android.webkit.CookieManager;
import android.webkit.ValueCallback;
import android.webkit.WebChromeClient;
import android.webkit.WebMessage;
import android.webkit.WebMessagePort;
import android.webkit.WebResourceError;
import android.webkit.WebResourceRequest;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.FrameLayout;
import android.util.SparseArray;
import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Locale;
import java.util.UUID;
import org.json.JSONObject;

/** Android IME adapter for the Rust-owned editor and NativeActivity surface. */
public class RustUiActivity extends NativeActivity {
    private static final int RUSTUI_CONTAINER_RESTORE_REQUEST = 47021;
    private static final long RUSTUI_CONTAINER_MAX_FILES = 100000L;
    private static final long RUSTUI_CONTAINER_MAX_BYTES = 8L * 1024L * 1024L * 1024L;
    private RustUiInput input;
    private RustUiAccessibilityView accessibility;
    private RustUiWebViewHost webViews;
    private View previousFocus;
    private volatile String containerRestorePickState;
    private volatile boolean containerRestorePickDirectory;

    // JNI methods belong to this class even when an app subclasses the activity.
    public final Class<?> rustUiNativeClass() {
        return RustUiActivity.class;
    }

    // Registered by the Rust host after NativeActivity has loaded librustui.so.
    private native void nativeImeEdit(long token, long field, long epoch, long sequence, int kind,
            String before, String after, String replacement, int start, int end,
            int anchor, int caret);
    private native void nativeImePreedit(long token, long field, long epoch, long sequence,
            String text, int anchor, int caret);
    private native void nativeImeKey(long token, long field, long epoch, int keyCode, int action, int meta);
    private native void nativeImeReady(long token, boolean ready);
    private native void nativeImeInsets(long token, int visibility, int visibleBottom);
    private native void nativeSystemInsets(long token, int left, int top, int right, int bottom);
    private native void nativeAccessibilityAction(long token, long node, int action, String text, double number);
    private native void nativeAccessibilityReady(long token, boolean ready);
    private native void nativeWebViewReady(long token, boolean ready, String reason);
    private native void nativeWebViewEvent(long token, long view, int kind, int code, String first, String second);

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        // The Rust scene owns the scrim on the native surface. Leave system
        // icons to the OS and avoid a second tint on devices that draw decor.
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_DRAWS_SYSTEM_BAR_BACKGROUNDS);
        if (Build.VERSION.SDK_INT < 35) {
            getWindow().setStatusBarColor(android.graphics.Color.TRANSPARENT);
        }
        previousFocus = getWindow().getDecorView().findFocus();
        accessibility = new RustUiAccessibilityView(this);
        ((ViewGroup) getWindow().getDecorView()).addView(accessibility, new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        input = new RustUiInput(this);
        FrameLayout.LayoutParams layout = new FrameLayout.LayoutParams(1, 1);
        addContentView(input, layout);
    }

    @Override protected void onDestroy() {
        if (webViews != null) { webViews.dispose(); webViews = null; }
        if (input != null) { input.dispose(); input.removeInsetsListener(); }
        if (accessibility != null) accessibility.dispose();
        super.onDestroy();
    }

    @Override protected void onResume() {
        super.onResume();
        if (webViews != null) webViews.resume();
    }

    @Override protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (requestCode != RUSTUI_CONTAINER_RESTORE_REQUEST) return;
        if (resultCode != RESULT_OK || data == null || data.getData() == null) {
            containerRestorePickState = "{\"cancelled\":true}";
            return;
        }
        final Uri uri = data.getData();
        final boolean directory = containerRestorePickDirectory;
        Thread worker = new Thread(new Runnable() { @Override public void run() {
            File cache = new File(getCacheDir(), "container-restore");
            if (!cache.isDirectory() && !cache.mkdirs()) {
                containerRestorePickState = restorePickError(
                        new IllegalStateException("Unable to create restore cache directory"));
                return;
            }
            clearRestoreCacheEntries(cache, null);
            String token = String.valueOf(System.currentTimeMillis());
            try {
                String path;
                if (directory) {
                    File root = new File(cache, "dir-" + token);
                    if (!root.mkdirs()) {
                        throw new IllegalStateException("Unable to create directory staging root");
                    }
                    long[] counts = new long[] {0L, 0L};
                    copyDocumentDirectory(uri, DocumentsContract.getTreeDocumentId(uri), root, counts);
                    path = root.getAbsolutePath();
                } else {
                    File output = new File(cache, "restore-" + token + ".zip");
                    copyDocumentInput(uri, output, new long[] {0L, 0L});
                    path = output.getAbsolutePath();
                }
                JSONObject result = new JSONObject();
                result.put("path", path);
                containerRestorePickState = result.toString();
            } catch (Throwable error) {
                containerRestorePickState = restorePickError(error);
            }
        }});
        worker.setDaemon(true);
        worker.start();
    }

    @Override protected void onPause() {
        if (webViews != null) webViews.pause();
        super.onPause();
    }

    @Override public void onConfigurationChanged(Configuration config) {
        super.onConfigurationChanged(config);
        if (webViews != null) {
            getWindow().getDecorView().post(new Runnable() { @Override public void run() {
                if (webViews != null) webViews.refresh();
            }});
        }
    }

    // These are called from the native event-loop thread; all View work is
    // posted to Android's main thread in the same order as the host commands.
    public void setRustUiSystemBarIcons(boolean darkStatus, boolean darkNavigation) {
        runOnUiThread(new Runnable() { @Override public void run() {
            View decor = getWindow().getDecorView();
            if (Build.VERSION.SDK_INT >= 30) {
                WindowInsetsController controller = getWindow().getInsetsController();
                if (controller == null) {
                    android.util.Log.w("RustUI", "System bar appearance controller is unavailable");
                    return;
                }
                int status = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS;
                int navigation = WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
                controller.setSystemBarsAppearance((darkStatus ? status : 0)
                        | (darkNavigation ? navigation : 0), status | navigation);
            } else {
                int flags = decor.getSystemUiVisibility();
                if (Build.VERSION.SDK_INT >= 23) {
                    flags = darkStatus ? flags | View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR
                            : flags & ~View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR;
                }
                if (Build.VERSION.SDK_INT >= 26) {
                    flags = darkNavigation ? flags | View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR
                            : flags & ~View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR;
                }
                decor.setSystemUiVisibility(flags);
            }
        }});
    }

    public void attachRustUiIme(long token) {
        runOnUiThread(new Runnable() { @Override public void run() {
            boolean ready = input != null && !isFinishing() && !isDestroyed();
            if (ready) { input.token = token; input.reportInsets(); }
            nativeImeReady(token, ready);
        }});
    }

    public void setRustUiImeEnabled(boolean enabled) {
        runOnUiThread(new Runnable() { @Override public void run() {
            if (input != null) input.setEnabledForEditor(enabled);
        }});
    }

    public void setRustUiImeState(long field, String text, int anchor, int caret, long sequence, long epoch, boolean obscured) {
        runOnUiThread(new Runnable() { @Override public void run() {
            if (input != null) input.sync(field, text, anchor, caret, sequence, epoch, obscured);
        }});
    }

    public void clearRustUiImeState() {
        runOnUiThread(new Runnable() { @Override public void run() {
            if (input != null) input.clearField();
        }});
    }

    public void showRustUiIme() {
        runOnUiThread(new Runnable() { @Override public void run() {
            if (input != null) input.showIme();
        }});
    }

    public void detachRustUiIme(long token) {
        runOnUiThread(new Runnable() { @Override public void run() {
            if (input != null && input.token == token) input.dispose();
        }});
    }

    public void attachRustUiAccessibility(long token) {
        runOnUiThread(new Runnable() { @Override public void run() {
            boolean ready = accessibility != null && !isFinishing() && !isDestroyed();
            if (ready) accessibility.attach(token);
            nativeAccessibilityReady(token, ready);
        }});
    }

    public void setRustUiAccessibilitySnapshot(long token, long root, boolean hasFocus, long focus,
            long[] ids, long[] parents, int[] roles, int[] flags, String[] names, String[] values,
            float[] bounds, float[] ranges, float scale) {
        runOnUiThread(new Runnable() { @Override public void run() {
            if (accessibility != null && accessibility.token == token) {
                accessibility.update(root, hasFocus, focus, ids, parents, roles, flags,
                        names, values, bounds, ranges, scale);
            }
        }});
    }

    public void clearRustUiAccessibility(long token) {
        runOnUiThread(new Runnable() { @Override public void run() {
            if (accessibility != null && accessibility.token == token) accessibility.clear();
        }});
    }

    public void detachRustUiAccessibility(long token) {
        runOnUiThread(new Runnable() { @Override public void run() {
            if (accessibility != null && accessibility.token == token) accessibility.dispose();
        }});
    }

    public void attachRustUiWebView(long token) {
        runOnUiThread(new Runnable() { @Override public void run() {
            if (isFinishing() || isDestroyed()) {
                nativeWebViewReady(token, false, "Activity is unavailable");
                return;
            }
            try {
                if (Build.VERSION.SDK_INT >= 26) {
                    if (WebView.getCurrentWebViewPackage() == null) {
                        nativeWebViewReady(token, false, "No Android WebView provider is installed");
                        return;
                    }
                } else {
                    WebView probe = new WebView(RustUiActivity.this);
                    probe.destroy();
                }
                webViews = new RustUiWebViewHost(token);
                nativeWebViewReady(token, true, null);
            } catch (RuntimeException | LinkageError error) {
                nativeWebViewReady(token, false, webViewError(error));
            }
        }});
    }

    public void createRustUiWebView(long token, long id, boolean html, String content,
            double x, double y, double width, double height, double scale, String origin) {
        runOnUiThread(new Runnable() { @Override public void run() {
            if (webViews == null || webViews.token != token) {
                nativeWebViewEvent(token, id, 3, 1, "Android WebView provider is unavailable", null);
                return;
            }
            webViews.create(id, html, content, x, y, width, height, scale, origin);
        }});
    }

    public void setRustUiWebViewBounds(long token, long id, double x, double y,
            double width, double height, double scale) {
        runOnUiThread(new Runnable() { @Override public void run() {
            if (webViews != null && webViews.token == token) webViews.bounds(id, x, y, width, height, scale);
            else nativeWebViewEvent(token, id, 3, 7, "Android WebView provider is unavailable", null);
        }});
    }

    public void setRustUiWebViewVisible(long token, long id, boolean visible) {
        runOnUiThread(new Runnable() { @Override public void run() {
            if (webViews != null && webViews.token == token) webViews.visible(id, visible);
            else nativeWebViewEvent(token, id, 3, 8, "Android WebView provider is unavailable", null);
        }});
    }

    public void controlRustUiWebView(long token, long id, int operation, String payload) {
        runOnUiThread(new Runnable() { @Override public void run() {
            if (webViews != null && webViews.token == token) webViews.control(id, operation, payload);
            else if (operation >= 9 && operation <= 12) {
                nativeWebViewEvent(token, id, 12, operation, "Android WebView provider is unavailable", null);
            }
            else {
                int code = operation == 6 ? 9 : operation == 7 ? 10 : operation == 8 ? 11 : operation + 1;
                nativeWebViewEvent(token, id, 3, code, "Android WebView provider is unavailable", null);
            }
        }});
    }

    public void detachRustUiWebView(long token) {
        runOnUiThread(new Runnable() { @Override public void run() {
            if (webViews != null && webViews.token == token) { webViews.dispose(); webViews = null; }
        }});
    }

    public String rustUiFilesDir() {
        return getFilesDir().getAbsolutePath();
    }

    public String rustUiExternalFilesDir() {
        java.io.File directory = getExternalFilesDir(null);
        return directory == null ? null : directory.getAbsolutePath();
    }

    public String rustUiNativeLibraryDir() {
        return getApplicationInfo().nativeLibraryDir;
    }

    public void rustUiPrepareKrkrEngine() {
        org.github.krkr2.flutter_engine_bridge.FlutterEngineBridgePlugin.prepare(this);
    }

    public String rustUiPrepareKrkrSurface(int width, int height) {
        return org.github.krkr2.flutter_engine_bridge.FlutterEngineBridgePlugin
                .prepareSurface(width, height);
    }

    public void rustUiReleaseKrkrSurface() {
        org.github.krkr2.flutter_engine_bridge.FlutterEngineBridgePlugin.detachSurface();
    }

    public int rustUiReadKrkrFrame(ByteBuffer destination) {
        return org.github.krkr2.flutter_engine_bridge.FlutterEngineBridgePlugin
                .readLatestFrame(destination);
    }

    public boolean rustUiHasAllFilesAccess() {
        return Build.VERSION.SDK_INT < Build.VERSION_CODES.R
                || Environment.isExternalStorageManager();
    }

    public String rustUiOpenAllFilesAccessSettings() {
        if (rustUiHasAllFilesAccess()) return "granted";
        try {
            Intent appSettings = new Intent(
                    Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION,
                    Uri.parse("package:" + getPackageName()));
            Intent allSettings = new Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION);
            Intent intent = appSettings.resolveActivity(getPackageManager()) != null
                    ? appSettings
                    : (allSettings.resolveActivity(getPackageManager()) != null
                            ? allSettings : null);
            if (intent == null) {
                return "error:Android does not provide an all-files access settings activity.";
            }
            intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            startActivity(intent);
            return "opened";
        } catch (Throwable error) {
            return "error:" + webViewError(error);
        }
    }

    public byte[] rustUiReadAsset(String path, int maxBytes) {
        if (path == null || path.isEmpty() || maxBytes <= 0) return null;
        try (InputStream input = getAssets().open(path)) {
            ByteArrayOutputStream output = new ByteArrayOutputStream();
            byte[] buffer = new byte[64 * 1024];
            while (true) {
                int read = input.read(buffer);
                if (read < 0) break;
                if (read > maxBytes - output.size()) return null;
                output.write(buffer, 0, read);
            }
            return output.toByteArray();
        } catch (Throwable error) {
            return null;
        }
    }

    public void rustUiStartRestorePicker(boolean directory) {
        if ("pending".equals(containerRestorePickState)) return;
        containerRestorePickState = "pending";
        containerRestorePickDirectory = directory;
        runOnUiThread(new Runnable() { @Override public void run() {
            if (isFinishing() || isDestroyed()) {
                containerRestorePickState = restorePickError(
                        new IllegalStateException("Activity is unavailable"));
                return;
            }
            Intent intent;
            if (directory) {
                intent = new Intent(Intent.ACTION_OPEN_DOCUMENT_TREE);
                intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION
                        | Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION);
            } else {
                intent = new Intent(Intent.ACTION_OPEN_DOCUMENT);
                intent.addCategory(Intent.CATEGORY_OPENABLE);
                intent.setType("*/*");
                intent.putExtra(Intent.EXTRA_MIME_TYPES, new String[] {
                        "application/zip", "application/x-zip-compressed", "application/octet-stream"
                });
                intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
            }
            try {
                startActivityForResult(intent, RUSTUI_CONTAINER_RESTORE_REQUEST);
            } catch (Throwable error) {
                containerRestorePickState = restorePickError(error);
            }
        }});
    }

    public String rustUiTakeContainerRestoreResult() {
        String value = containerRestorePickState;
        if (value == null) return "";
        if (!"pending".equals(value)) containerRestorePickState = null;
        return value;
    }

    public void rustUiDiscardContainerRestoreSource(String path) {
        if (path == null || path.isEmpty()) return;
        try {
            File root = new File(getCacheDir(), "container-restore").getCanonicalFile();
            File source = new File(path).getCanonicalFile();
            String prefix = root.getAbsolutePath() + File.separator;
            if (!source.getAbsolutePath().startsWith(prefix)) return;
            deleteRestoreTree(source);
        } catch (Throwable ignored) {
        }
    }

    private static void clearRestoreCacheEntries(File cache, File keep) {
        File[] children = cache.listFiles();
        if (children == null) return;
        for (File child : children) {
            if (keep != null && keep.equals(child)) continue;
            deleteRestoreTree(child);
        }
    }

    private static void deleteRestoreTree(File target) {
        File[] children = target.isDirectory() ? target.listFiles() : null;
        if (children != null) {
            for (File child : children) deleteRestoreTree(child);
        }
        target.delete();
    }

    private String restorePickError(Throwable error) {
        try {
            return new JSONObject().put("error", webViewError(error)).toString();
        } catch (Throwable ignored) {
            return "{\"error\":\"Restore file selection failed\"}";
        }
    }

    private void copyDocumentInput(Uri uri, File output, long[] counts) throws Exception {
        File parent = output.getParentFile();
        if (parent != null && !parent.isDirectory() && !parent.mkdirs()) {
            throw new IllegalStateException("Unable to create restore file directory");
        }
        InputStream input = getContentResolver().openInputStream(uri);
        if (input == null) throw new IllegalStateException("Unable to open selected document");
        try (InputStream stream = input; FileOutputStream file = new FileOutputStream(output)) {
            byte[] buffer = new byte[256 * 1024];
            while (true) {
                int read = stream.read(buffer);
                if (read < 0) break;
                counts[1] += read;
                if (counts[1] > RUSTUI_CONTAINER_MAX_BYTES) {
                    throw new IllegalStateException("Selected restore source exceeds safety limit");
                }
                file.write(buffer, 0, read);
            }
        }
    }

    private void copyDocumentDirectory(Uri treeUri, String documentId, File target,
            long[] counts) throws Exception {
        Uri childrenUri = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, documentId);
        Cursor cursor = getContentResolver().query(childrenUri, new String[] {
                DocumentsContract.Document.COLUMN_DOCUMENT_ID,
                DocumentsContract.Document.COLUMN_DISPLAY_NAME,
                DocumentsContract.Document.COLUMN_MIME_TYPE
        }, null, null, null);
        if (cursor == null) {
            throw new IllegalStateException("Unable to enumerate selected directory");
        }
        try {
            while (cursor.moveToNext()) {
                String id = cursor.getString(0);
                String name = cursor.getString(1);
                String mime = cursor.getString(2);
                if (id == null || name == null) continue;
                String trimmed = name.trim();
                if (trimmed.isEmpty() || ".".equals(trimmed) || "..".equals(trimmed)) {
                    throw new IllegalStateException("Selected directory contains an unsafe name");
                }
                String safeName = trimmed.replace('/', '_').replace('\\', '_')
                        .replace("\u0000", "");
                File child = new File(target, safeName);
                Uri childUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, id);
                if (DocumentsContract.Document.MIME_TYPE_DIR.equals(mime)) {
                    if (!child.mkdirs() && !child.isDirectory()) {
                        throw new IllegalStateException("Unable to create restore directory");
                    }
                    copyDocumentDirectory(treeUri, id, child, counts);
                } else {
                    counts[0] += 1L;
                    if (counts[0] > RUSTUI_CONTAINER_MAX_FILES) {
                        throw new IllegalStateException(
                                "Selected directory contains too many files");
                    }
                    copyDocumentInput(childUri, child, counts);
                }
            }
        } finally {
            cursor.close();
        }
    }

    @SuppressWarnings("deprecation")
    private PackageInfo rustUiPackageInfo(String packageId) {
        try {
            if (Build.VERSION.SDK_INT >= 33) {
                return getPackageManager().getPackageInfo(
                        packageId, PackageManager.PackageInfoFlags.of(0));
            }
            return getPackageManager().getPackageInfo(packageId, 0);
        } catch (PackageManager.NameNotFoundException error) {
            return null;
        }
    }

    public String rustUiProbePackage(String packageId) {
        try {
            PackageInfo info = rustUiPackageInfo(packageId);
            JSONObject result = new JSONObject();
            result.put("packageId", packageId);
            result.put("installed", info != null);
            result.put("launchable", getPackageManager().getLaunchIntentForPackage(packageId) != null);
            if (info != null) {
                result.put("versionName", info.versionName == null ? JSONObject.NULL : info.versionName);
                result.put("versionCode", Build.VERSION.SDK_INT >= 28
                        ? info.getLongVersionCode() : (long) info.versionCode);
            }
            return result.toString();
        } catch (Throwable error) {
            return "{\"packageId\":" + JSONObject.quote(packageId)
                    + ",\"installed\":false,\"launchable\":false}";
        }
    }

    public String rustUiLaunchApplication(String[] packageIds, String launcherId,
            String targetPath, boolean allowTargetPath) {
        try {
            String[] ids = packageIds == null ? new String[0] : packageIds;
            for (String packageId : ids) {
                Intent targetIntent = null;
                if ("ppsspp".equals(launcherId) && allowTargetPath) {
                    targetIntent = buildPpssppLaunchIntent(packageId, targetPath);
                }
                Intent intent = targetIntent != null
                        ? targetIntent
                        : getPackageManager().getLaunchIntentForPackage(packageId);
                if (intent == null) continue;
                intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
                startActivity(intent);
                boolean canOpenTarget = targetIntent != null;
                JSONObject result = new JSONObject();
                result.put("started", true);
                result.put("packageId", packageId);
                result.put("canOpenTarget", canOpenTarget);
                result.put("message", canOpenTarget
                        ? "External application opened the selected game"
                        : "External application opened; choose the game inside it");
                return result.toString();
            }
        } catch (Throwable error) {
            return "{\"started\":false,\"canOpenTarget\":false,\"message\":"
                    + JSONObject.quote("External application launch failed: " + webViewError(error)) + "}";
        }
        return "{\"started\":false,\"canOpenTarget\":false,"
                + "\"message\":\"No launchable external application was found\"}";
    }

    private Intent buildPpssppLaunchIntent(String packageId, String targetPath) {
        String normalized = targetPath == null ? "" : targetPath.trim();
        if (normalized.isEmpty()) return null;
        File targetFile = new File(normalized);
        if (!targetFile.isFile()) return null;
        try {
            Uri uri = new Uri.Builder()
                    .scheme("content")
                    .authority(getPackageName() + ".fileProvider")
                    .path(targetFile.getCanonicalPath())
                    .build();
            Intent intent = new Intent(Intent.ACTION_VIEW);
            intent.setPackage(packageId);
            intent.addCategory(Intent.CATEGORY_DEFAULT);
            intent.setDataAndType(uri, "application/octet-stream");
            intent.setClipData(ClipData.newRawUri("GameLauncher ROM", uri));
            intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK
                    | Intent.FLAG_GRANT_READ_URI_PERMISSION);
            if (intent.resolveActivity(getPackageManager()) == null) return null;
            return intent;
        } catch (IllegalArgumentException | SecurityException | java.io.IOException error) {
            return null;
        }
    }

    public boolean rustUiOpenExternalUrl(String url) {
        try {
            Intent intent = new Intent(Intent.ACTION_VIEW, Uri.parse(url));
            intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            startActivity(intent);
            return true;
        } catch (Throwable error) {
            return false;
        }
    }

    public void rustUiSetClipboardText(String text) {
        ClipboardManager clipboard =
                (ClipboardManager) getSystemService(Context.CLIPBOARD_SERVICE);
        if (clipboard != null) {
            clipboard.setPrimaryClip(ClipData.newPlainText("Game Launcher", text));
        }
    }

    public String rustUiGetClipboardText() {
        ClipboardManager clipboard =
                (ClipboardManager) getSystemService(Context.CLIPBOARD_SERVICE);
        if (clipboard == null || !clipboard.hasPrimaryClip()) return "";
        ClipData clip = clipboard.getPrimaryClip();
        if (clip == null || clip.getItemCount() == 0) return "";
        CharSequence value = clip.getItemAt(0).coerceToText(this);
        return value == null ? "" : value.toString();
    }

    private String webViewError(Throwable error) {
        String message = error.getMessage();
        return error.getClass().getSimpleName() + (message == null ? "" : ": " + message);
    }

    /** Owns real WebViews in separate windows over NativeActivity's taken surface. */
    private final class RustUiWebViewHost {
        final long token;
        final WindowManager manager = (WindowManager) getSystemService(Context.WINDOW_SERVICE);
        final HashMap<Long, Panel> panels = new HashMap<>();

        RustUiWebViewHost(long token) { this.token = token; }

        private final class Panel {
            final long id;
            final String origin;
            final FrameLayout container;
            final WebView web;
            final WindowManager.LayoutParams layout;
            double x, y, width, height, scale;
            boolean requestedVisible = true;
            boolean attached;
            boolean disposed;
            int generation;
            WebMessagePort port;

            Panel(long id, String origin, double x, double y, double width, double height, double scale) {
                this.id = id; this.origin = origin;
                this.x = x; this.y = y; this.width = width; this.height = height; this.scale = scale;
                container = new FrameLayout(RustUiActivity.this) {
                    private Runnable unregisterBack;

                    @Override protected void onAttachedToWindow() {
                        super.onAttachedToWindow();
                        if (Build.VERSION.SDK_INT >= 33) {
                            unregisterBack = registerPanelBack(this, Panel.this::navigateBack);
                        }
                    }

                    @Override protected void onDetachedFromWindow() {
                        if (unregisterBack != null) {
                            unregisterBack.run();
                            unregisterBack = null;
                        }
                        super.onDetachedFromWindow();
                    }

                    // The panel can own key focus while none of the document's
                    // views has requested it. Handle Back at the window root.
                    @Override public boolean dispatchKeyEvent(KeyEvent event) {
                        if (event.getKeyCode() != KeyEvent.KEYCODE_BACK) {
                            return super.dispatchKeyEvent(event);
                        }
                        if (event.getAction() == KeyEvent.ACTION_UP && !event.isCanceled()) {
                            navigateBack();
                        }
                        return true;
                    }
                };
                container.setClipChildren(true);
                web = new WebView(RustUiActivity.this);
                web.getSettings().setJavaScriptEnabled(true);
                container.addView(web);
                layout = new WindowManager.LayoutParams(1, 1,
                        WindowManager.LayoutParams.TYPE_APPLICATION_PANEL,
                        WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL
                                | WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN
                                | WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS
                                | WindowManager.LayoutParams.FLAG_HARDWARE_ACCELERATED,
                        PixelFormat.TRANSLUCENT);
                layout.token = getWindow().getDecorView().getWindowToken();
                layout.gravity = Gravity.TOP | Gravity.LEFT;
                layout.softInputMode = WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE;
                if (Build.VERSION.SDK_INT >= 28)
                    layout.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
                if (Build.VERSION.SDK_INT >= 30) layout.setFitInsetsTypes(0);
                layout.setTitle("Must You WebView");
            }

            void navigateBack() {
                if (disposed || !attached || !requestedVisible) return;
                if (web.canGoBack()) web.goBack();
                else nativeWebViewEvent(token, id, 11, 0, null, null);
            }

            void closePort() {
                generation++;
                if (port != null) {
                    WebMessagePort old = port;
                    port = null;
                    try { old.close(); }
                    catch (RuntimeException error) { nativeWebViewEvent(token, id, 3, 12, webViewError(error), null); }
                }
            }

            void destroy() {
                if (disposed) return;
                closePort();
                if (attached) { manager.removeViewImmediate(container); attached = false; }
                web.stopLoading();
                container.removeView(web);
                web.destroy();
                disposed = true;
            }

            void layout() {
                if (disposed) return;
                View decor = getWindow().getDecorView();
                if (decor.getWindowToken() == null || decor.getWidth() <= 0 || decor.getHeight() <= 0)
                    throw new IllegalStateException("parent surface is not attached");
                int left = (int) Math.round(x * scale), top = (int) Math.round(y * scale);
                int right = (int) Math.round((x + width) * scale), bottom = (int) Math.round((y + height) * scale);
                int clipLeft = Math.max(0, left), clipTop = Math.max(0, top);
                int clipRight = Math.min(decor.getWidth(), right), clipBottom = Math.min(decor.getHeight(), bottom);
                boolean show = requestedVisible && clipRight > clipLeft && clipBottom > clipTop;
                if (!show) {
                    if (attached) { manager.removeViewImmediate(container); attached = false; }
                    return;
                }
                int[] location = new int[2];
                decor.getLocationOnScreen(location);
                int nextX = location[0] + clipLeft, nextY = location[1] + clipTop;
                int nextWidth = clipRight - clipLeft, nextHeight = clipBottom - clipTop;
                boolean changed = layout.x != nextX || layout.y != nextY
                        || layout.width != nextWidth || layout.height != nextHeight;
                layout.x = nextX; layout.y = nextY; layout.width = nextWidth; layout.height = nextHeight;
                FrameLayout.LayoutParams child = new FrameLayout.LayoutParams(
                        Math.max(1, right - left), Math.max(1, bottom - top));
                child.leftMargin = left - clipLeft; child.topMargin = top - clipTop;
                web.setLayoutParams(child);
                if (!attached) { manager.addView(container, layout); attached = true; }
                else if (changed) manager.updateViewLayout(container, layout);
            }
        }

        @android.annotation.TargetApi(33)
        private Runnable registerPanelBack(View container, Runnable action) {
            android.window.OnBackInvokedDispatcher dispatcher = container.findOnBackInvokedDispatcher();
            if (dispatcher == null) return null;
            android.window.OnBackInvokedCallback callback = action::run;
            dispatcher.registerOnBackInvokedCallback(
                    android.window.OnBackInvokedDispatcher.PRIORITY_DEFAULT, callback);
            return () -> dispatcher.unregisterOnBackInvokedCallback(callback);
        }

        void create(long id, boolean html, String content, double x, double y, double width,
                double height, double scale, String origin) {
            Panel panel = null;
            try {
                if (panels.containsKey(id)) throw new IllegalStateException("WebView id already exists");
                panel = new Panel(id, origin, x, y, width, height, scale);
                final Panel created = panel;
                panel.web.setWebViewClient(new WebViewClient() {
                    private boolean block(WebView view, String url) {
                        if (created.origin == null || sameOrigin(url, created.origin)) return false;
                        nativeWebViewEvent(token, created.id, 2, 0, url, null);
                        return true;
                    }
                    @Override public boolean shouldOverrideUrlLoading(WebView view, String url) { return block(view, url); }
                    @Override public boolean shouldOverrideUrlLoading(WebView view, WebResourceRequest request) {
                        return request.isForMainFrame() && block(view, request.getUrl().toString());
                    }
                    @Override public void onPageStarted(WebView view, String url, Bitmap icon) {
                        created.closePort();
                        if (block(view, url)) { view.stopLoading(); return; }
                        nativeWebViewEvent(token, created.id, 5, 0, url, null);
                    }
                    @Override public void onPageFinished(WebView view, String url) {
                        if (created.disposed || block(view, url)) return;
                        nativeWebViewEvent(token, created.id, 6, 0, url, null);
                        history(created);
                        if (created.origin != null) installPort(created);
                    }
                    @Override public void doUpdateVisitedHistory(WebView view, String url, boolean reload) {
                        if (!created.disposed) history(created);
                    }
                    @Override public void onReceivedError(WebView view, WebResourceRequest request, WebResourceError error) {
                        if (!created.disposed && request.isForMainFrame())
                            nativeWebViewEvent(token, created.id, 3, 2, error.getDescription().toString(), null);
                    }
                });
                panel.web.setWebChromeClient(new WebChromeClient() {
                    @Override public void onReceivedTitle(WebView view, String title) {
                        if (!created.disposed) nativeWebViewEvent(token, created.id, 7, 0, title, null);
                    }
                    @Override public void onProgressChanged(WebView view, int progress) {
                        if (!created.disposed) nativeWebViewEvent(token, created.id, 8, progress, null, null);
                    }
                });
                panels.put(id, panel);
                panel.layout();
                nativeWebViewEvent(token, id, 1, 0, null, null);
                if (html) panel.web.loadDataWithBaseURL(null, content, "text/html", "UTF-8", null);
                else panel.web.loadUrl(content);
            } catch (RuntimeException | LinkageError error) {
                panels.remove(id);
                String message = webViewError(error);
                if (panel != null) {
                    try { panel.destroy(); }
                    catch (RuntimeException cleanup) { message += "; cleanup: " + webViewError(cleanup); }
                }
                nativeWebViewEvent(token, id, 3, 1, message, null);
            }
        }

        void bounds(long id, double x, double y, double width, double height, double scale) {
            Panel panel = panels.get(id);
            if (panel == null) { nativeWebViewEvent(token, id, 3, 7, "WebView is unavailable", null); return; }
            panel.x = x; panel.y = y; panel.width = width; panel.height = height; panel.scale = scale;
            try { panel.layout(); }
            catch (RuntimeException error) { nativeWebViewEvent(token, id, 3, 7, webViewError(error), null); }
        }

        void visible(long id, boolean visible) {
            Panel panel = panels.get(id);
            if (panel == null) { nativeWebViewEvent(token, id, 3, 8, "WebView is unavailable", null); return; }
            panel.requestedVisible = visible;
            try { panel.layout(); }
            catch (RuntimeException error) { nativeWebViewEvent(token, id, 3, 8, webViewError(error), null); }
        }

        void control(long id, int operation, String payload) {
            Panel panel = panels.get(id);
            if (operation >= 9 && operation <= 12) {
                clearStorage(id, panel, operation);
                return;
            }
            try {
                if (panel == null) throw new IllegalStateException("WebView is unavailable");
                switch (operation) {
                    case 1:
                        if (panel.origin != null && !sameOrigin(payload, panel.origin))
                            throw new IllegalStateException("navigation to an untrusted origin is blocked for this bridge");
                        panel.web.loadUrl(payload); break;
                    case 2: panel.web.reload(); break;
                    case 3: if (panel.web.canGoBack()) panel.web.goBack(); break;
                    case 4: if (panel.web.canGoForward()) panel.web.goForward(); break;
                    case 5: panel.web.stopLoading(); break;
                    case 6: case 7:
                        if (panel.origin == null || !sameOrigin(panel.web.getUrl(), panel.origin))
                            throw new IllegalStateException("script execution requires the trusted origin");
                        panel.web.evaluateJavascript(payload, null); break;
                    case 8:
                        panel.destroy();
                        panels.remove(id);
                        nativeWebViewEvent(token, id, 10, 0, null, null); break;
                    default: throw new IllegalArgumentException("unknown WebView operation");
                }
            } catch (RuntimeException | LinkageError error) {
                int code = operation == 6 ? 9 : operation == 7 ? 10 : operation == 8 ? 11 : operation + 1;
                nativeWebViewEvent(token, id, 3, code, webViewError(error), null);
            }
        }

        private void clearStorage(long id, Panel panel, int operation) {
            try {
                if (panel == null) throw new IllegalStateException("WebView is unavailable");
                switch (operation) {
                    case 9:
                        panel.web.clearCache(true);
                        break;
                    case 10:
                    case 11:
                        // A false callback means there were no matching cookies to remove.
                        ValueCallback<Boolean> done = removed ->
                                nativeWebViewEvent(token, id, 12, operation, null, null);
                        CookieManager cookies = CookieManager.getInstance();
                        if (operation == 10) cookies.removeAllCookies(done);
                        else cookies.removeSessionCookies(done);
                        return;
                    case 12:
                        panel.web.clearHistory();
                        history(panel);
                        break;
                    default:
                        throw new IllegalArgumentException("Unknown storage operation");
                }
                nativeWebViewEvent(token, id, 12, operation, null, null);
            } catch (RuntimeException | LinkageError error) {
                nativeWebViewEvent(token, id, 12, operation, webViewError(error), null);
            }
        }

        void refresh() {
            for (Panel panel : panels.values()) {
                try { panel.layout(); }
                catch (RuntimeException error) { nativeWebViewEvent(token, panel.id, 3, 7, webViewError(error), null); }
            }
        }

        void pause() { for (Panel panel : panels.values()) panel.web.onPause(); }
        void resume() { for (Panel panel : panels.values()) panel.web.onResume(); }
        void dispose() {
            for (Panel panel : panels.values()) {
                try { panel.destroy(); }
                catch (RuntimeException error) { nativeWebViewEvent(token, panel.id, 3, 11, webViewError(error), null); }
            }
            panels.clear();
            nativeWebViewReady(token, false, "Activity was destroyed");
        }

        private void history(Panel panel) {
            int flags = (panel.web.canGoBack() ? 1 : 0) | (panel.web.canGoForward() ? 2 : 0);
            nativeWebViewEvent(token, panel.id, 9, flags, null, null);
        }

        private boolean sameOrigin(String value, String expected) {
            if (value == null || expected == null) return false;
            Uri actual = Uri.parse(value), allowed = Uri.parse(expected);
            String scheme = actual.getScheme(), host = actual.getHost();
            if (scheme == null || host == null || !scheme.equalsIgnoreCase(allowed.getScheme())
                    || !host.equalsIgnoreCase(allowed.getHost())) return false;
            int actualPort = actual.getPort(), allowedPort = allowed.getPort();
            int defaultPort = scheme.equalsIgnoreCase("https") ? 443 : 80;
            return (actualPort < 0 ? defaultPort : actualPort) == (allowedPort < 0 ? defaultPort : allowedPort);
        }

        private void installPort(Panel panel) {
            if (panel.disposed || !sameOrigin(panel.web.getUrl(), panel.origin)) return;
            panel.closePort();
            final int generation = panel.generation;
            final String nonce = UUID.randomUUID().toString();
            String script = "(function(){if(window.top!==window||location.origin!==" + JSONObject.quote(panel.origin)
                    + ")return false;var n=" + JSONObject.quote(nonce)
                    + ";function f(e){if(e.data!==n||!e.ports||e.ports.length!==1)return;"
                    + "window.removeEventListener('message',f);var p=e.ports[0];"
                    + "Object.defineProperty(window,'ipc',{configurable:true,value:{postMessage:function(m){p.postMessage(String(m));}}});"
                    + "window.dispatchEvent(new Event('rustui:ready'));}window.addEventListener('message',f);return true;})()";
            try {
                panel.web.evaluateJavascript(script, new ValueCallback<String>() {
                    @Override public void onReceiveValue(String value) {
                        if (panel.disposed || panel.generation != generation || !sameOrigin(panel.web.getUrl(), panel.origin)) return;
                        if (!"true".equals(value)) {
                            nativeWebViewEvent(token, panel.id, 3, 12, "trusted bridge initialization failed", null);
                            return;
                        }
                        try {
                            WebMessagePort[] ports = panel.web.createWebMessageChannel();
                            panel.port = ports[0];
                            panel.port.setWebMessageCallback(new WebMessagePort.WebMessageCallback() {
                                @Override public void onMessage(WebMessagePort source, WebMessage message) {
                                    String current = panel.web.getUrl();
                                    if (!panel.disposed && panel.generation == generation && panel.port == source
                                            && sameOrigin(current, panel.origin))
                                        nativeWebViewEvent(token, panel.id, 4, 0, current, message.getData());
                                }
                            });
                            panel.web.postWebMessage(new WebMessage(nonce, new WebMessagePort[]{ports[1]}), Uri.parse(panel.origin));
                        } catch (RuntimeException | LinkageError error) {
                            panel.closePort();
                            nativeWebViewEvent(token, panel.id, 3, 12, webViewError(error), null);
                        }
                    }
                });
            } catch (RuntimeException | LinkageError error) {
                nativeWebViewEvent(token, panel.id, 3, 12, webViewError(error), null);
            }
        }
    }

    /** Virtual nodes; the Rust scene remains the only visual surface. */
    private final class RustUiAccessibilityView extends View
            implements AccessibilityManager.AccessibilityStateChangeListener {
        private final AccessibilityManager manager;
        private final Provider provider = new Provider();
        private final HashMap<Long, Integer> virtualIds = new HashMap<>();
        private final SparseArray<Item> items = new SparseArray<>();
        private int nextId = 1;
        private int rootId = View.NO_ID;
        private int accessibilityFocus = View.NO_ID;
        private int hover = View.NO_ID;
        private long inputFocus;
        private boolean hasInputFocus;
        private long token;

        RustUiAccessibilityView(Context context) {
            super(context);
            manager = (AccessibilityManager) context.getSystemService(Context.ACCESSIBILITY_SERVICE);
            setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_YES);
            setFocusable(false);
            setWillNotDraw(true);
        }

        void attach(long newToken) {
            if (token == 0) manager.addAccessibilityStateChangeListener(this);
            token = newToken;
        }

        @Override public void onAccessibilityStateChanged(boolean enabled) {
            // Availability of the provider is distinct from service activity.
            // Ask the native bridge to refresh its subscription on both edges.
            if (token != 0) nativeAccessibilityReady(token, true);
        }

        @Override public AccessibilityNodeProvider getAccessibilityNodeProvider() { return provider; }

        private final class Item {
            long id;
            long parent;
            int virtualId;
            int parentId;
            int role;
            int flags;
            String name;
            String value;
            Rect bounds;
            float min, max, current;
            final ArrayList<Integer> children = new ArrayList<>();
            boolean disabled() { return (flags & 2) != 0; }
            boolean canScroll() {
                return role == 11 && (flags & 64) != 0 && (flags & 128) == 0
                        && !disabled() && max > min;
            }
            boolean interactive() {
                return (flags & 128) == 0 && ((role >= 4 && role <= 9) || role == 13);
            }
        }

        private int virtualId(long id) {
            Integer existing = virtualIds.get(id);
            if (existing != null) return existing;
            int assigned = nextId++;
            virtualIds.put(id, assigned);
            return assigned;
        }

        void update(long root, boolean hasFocus, long focus, long[] ids, long[] parents,
                int[] roles, int[] flags, String[] names, String[] values,
                float[] bounds, float[] ranges, float scale) {
            boolean focusChanged = hasInputFocus != hasFocus || (hasFocus && inputFocus != focus);
            hasInputFocus = hasFocus;
            inputFocus = focus;
            SparseArray<Item> next = new SparseArray<>();
            for (int i = 0; i < ids.length; i++) {
                Item item = new Item();
                item.id = ids[i]; item.parent = parents[i]; item.virtualId = virtualId(ids[i]);
                item.role = roles[i]; item.flags = flags[i]; item.name = names[i]; item.value = values[i];
                item.bounds = new Rect(Math.round(bounds[i * 4] * scale),
                        Math.round(bounds[i * 4 + 1] * scale),
                        Math.round((bounds[i * 4] + bounds[i * 4 + 2]) * scale),
                        Math.round((bounds[i * 4 + 1] + bounds[i * 4 + 3]) * scale));
                item.min = ranges[i * 3]; item.max = ranges[i * 3 + 1]; item.current = ranges[i * 3 + 2];
                next.put(item.virtualId, item);
            }
            Integer mappedRoot = virtualIds.get(root);
            int nextRoot = mappedRoot == null ? View.NO_ID : mappedRoot;
            if (accessibilityFocus != View.NO_ID && next.get(accessibilityFocus) == null) {
                sendEvent(accessibilityFocus, AccessibilityEvent.TYPE_VIEW_ACCESSIBILITY_FOCUS_CLEARED);
                accessibilityFocus = View.NO_ID;
            }
            if (hover != View.NO_ID && next.get(hover) == null) {
                sendEvent(hover, AccessibilityEvent.TYPE_VIEW_HOVER_EXIT);
                hover = View.NO_ID;
            }
            items.clear();
            for (int i = 0; i < next.size(); i++) items.put(next.keyAt(i), next.valueAt(i));
            rootId = nextRoot;
            for (int i = 0; i < items.size(); i++) {
                Item item = items.valueAt(i);
                if (item.virtualId == rootId) { item.parentId = View.NO_ID; continue; }
                Integer parent = (item.flags & 1) != 0 ? virtualIds.get(item.parent) : null;
                item.parentId = parent != null && items.get(parent) != null ? parent : rootId;
                Item parentItem = items.get(item.parentId);
                if (parentItem != null) parentItem.children.add(item.virtualId);
            }
            sendAccessibilityEvent(AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED);
            if (focusChanged && hasInputFocus) {
                Integer focused = virtualIds.get(inputFocus);
                if (focused != null) sendEvent(focused, AccessibilityEvent.TYPE_VIEW_FOCUSED);
            }
        }

        void clear() {
            if (accessibilityFocus != View.NO_ID)
                sendEvent(accessibilityFocus, AccessibilityEvent.TYPE_VIEW_ACCESSIBILITY_FOCUS_CLEARED);
            items.clear(); rootId = View.NO_ID; accessibilityFocus = View.NO_ID;
            hover = View.NO_ID; hasInputFocus = false;
            sendAccessibilityEvent(AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED);
        }

        void dispose() {
            long old = token;
            if (old != 0) manager.removeAccessibilityStateChangeListener(this);
            clear();
            token = 0;
            if (old != 0) nativeAccessibilityReady(old, false);
        }

        private String className(int role) {
            switch (role) {
                case 1: return "android.app.Dialog";
                case 2: case 3: return "android.widget.TextView";
                case 4: return "android.widget.Button";
                case 5: return "android.widget.Switch";
                case 6: return "android.widget.CheckBox";
                case 7: return "android.widget.RadioButton";
                case 8: return "android.widget.EditText";
                case 9: return "android.widget.SeekBar";
                case 10: return "android.widget.ProgressBar";
                case 11: return "android.widget.ScrollView";
                case 13: return "android.widget.Button";
                case 14: return "android.widget.TabWidget";
                case 15: return "android.widget.ImageView";
                default: return "android.view.ViewGroup";
            }
        }

        private void sendEvent(int id, int type) {
            if (manager == null || !manager.isEnabled() || getParent() == null) return;
            Item item = items.get(id);
            if (item == null) return;
            AccessibilityEvent event = AccessibilityEvent.obtain(type);
            event.setPackageName(getContext().getPackageName());
            event.setClassName(className(item.role));
            event.setEnabled(!item.disabled());
            event.setSource(this, id);
            if (item.name != null && !item.name.isEmpty()) event.setContentDescription(item.name);
            getParent().requestSendAccessibilityEvent(this, event);
        }

        @Override public boolean dispatchHoverEvent(MotionEvent event) {
            if (manager == null || !manager.isTouchExplorationEnabled()) return super.dispatchHoverEvent(event);
            int action = event.getActionMasked();
            if (action != MotionEvent.ACTION_HOVER_ENTER && action != MotionEvent.ACTION_HOVER_MOVE
                    && action != MotionEvent.ACTION_HOVER_EXIT) return super.dispatchHoverEvent(event);
            int next = View.NO_ID;
            if (action != MotionEvent.ACTION_HOVER_EXIT) {
                int[] surfaceLocation = new int[2], viewLocation = new int[2];
                getWindow().getDecorView().getLocationOnScreen(surfaceLocation);
                getLocationOnScreen(viewLocation);
                int x = (int) event.getX() + viewLocation[0] - surfaceLocation[0];
                int y = (int) event.getY() + viewLocation[1] - surfaceLocation[1];
                for (int i = items.size() - 1; i >= 0; i--) {
                    Item item = items.valueAt(i);
                    if (item.bounds.contains(x, y)) { next = item.virtualId; break; }
                }
            }
            if (next != hover) {
                if (hover != View.NO_ID) sendEvent(hover, AccessibilityEvent.TYPE_VIEW_HOVER_EXIT);
                hover = next;
                if (hover != View.NO_ID) sendEvent(hover, AccessibilityEvent.TYPE_VIEW_HOVER_ENTER);
            }
            return next != View.NO_ID || action == MotionEvent.ACTION_HOVER_EXIT;
        }

        private final class Provider extends AccessibilityNodeProvider {
            @Override public AccessibilityNodeInfo createAccessibilityNodeInfo(int id) {
                if (id == View.NO_ID) {
                    AccessibilityNodeInfo node = AccessibilityNodeInfo.obtain(RustUiAccessibilityView.this);
                    onInitializeAccessibilityNodeInfo(node);
                    node.setFocusable(false);
                    if (rootId != View.NO_ID) node.addChild(RustUiAccessibilityView.this, rootId);
                    return node;
                }
                Item item = items.get(id);
                if (item == null) return null;
                AccessibilityNodeInfo node = AccessibilityNodeInfo.obtain(RustUiAccessibilityView.this, id);
                node.setPackageName(getContext().getPackageName());
                node.setClassName(className(item.role));
                node.setImportantForAccessibility(true);
                if (item.parentId == View.NO_ID) node.setParent(RustUiAccessibilityView.this);
                else node.setParent(RustUiAccessibilityView.this, item.parentId);
                for (Integer child : item.children) node.addChild(RustUiAccessibilityView.this, child);
                Rect parentBounds = new Rect(item.bounds);
                Item parent = items.get(item.parentId);
                if (parent != null) parentBounds.offset(-parent.bounds.left, -parent.bounds.top);
                int[] surfaceLocation = new int[2], viewLocation = new int[2];
                getWindow().getDecorView().getLocationOnScreen(surfaceLocation);
                getLocationOnScreen(viewLocation);
                int dx = surfaceLocation[0] - viewLocation[0];
                int dy = surfaceLocation[1] - viewLocation[1];
                if (parent == null) parentBounds.offset(dx, dy);
                node.setBoundsInParent(parentBounds);
                Rect screen = new Rect(item.bounds);
                screen.offset(surfaceLocation[0], surfaceLocation[1]);
                node.setBoundsInScreen(screen);
                Rect visible = new Rect();
                Rect local = new Rect(item.bounds);
                local.offset(dx, dy);
                node.setVisibleToUser(isShown() && getLocalVisibleRect(visible)
                        && !local.isEmpty() && Rect.intersects(visible, local));
                node.setEnabled(!item.disabled());
                node.setFocusable(!item.disabled() && item.interactive());
                node.setFocused(hasInputFocus && item.id == inputFocus);
                node.setAccessibilityFocused(accessibilityFocus == id);
                if ((item.flags & 4) != 0) { node.setCheckable(true); node.setChecked((item.flags & 8) != 0); }
                if ((item.flags & 16) != 0) node.setSelected((item.flags & 32) != 0);
                if (item.role == 14) node.setCollectionInfo(
                        AccessibilityNodeInfo.CollectionInfo.obtain(1, item.children.size(), false,
                                AccessibilityNodeInfo.CollectionInfo.SELECTION_MODE_SINGLE));
                if (item.role == 13 && parent != null && parent.role == 14) node.setCollectionItemInfo(
                        AccessibilityNodeInfo.CollectionItemInfo.obtain(0, 1,
                                parent.children.indexOf(item.virtualId), 1, false, (item.flags & 32) != 0));
                if (item.role != 11 && (item.flags & 64) != 0) node.setRangeInfo(AccessibilityNodeInfo.RangeInfo.obtain(
                        AccessibilityNodeInfo.RangeInfo.RANGE_TYPE_FLOAT, item.min, item.max, item.current));
                if (item.role == 9 && item.value != null && !item.value.isEmpty()) {
                    if (Build.VERSION.SDK_INT >= 30) node.setStateDescription(item.value);
                    else node.setContentDescription(item.name + " " + item.value);
                }
                if (item.role == 8) {
                    node.setEditable(!item.disabled() && item.interactive());
                    if ((item.flags & 256) != 0) {
                        node.setPassword(true);
                        node.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_PASSWORD);
                    }
                    node.setText(item.value == null ? "" : item.value);
                    if (Build.VERSION.SDK_INT >= 26) node.setHintText(item.name);
                    else node.setContentDescription(item.name);
                } else if (item.role == 15) {
                    node.setContentDescription(item.name == null || item.name.isEmpty() ? item.value : item.name);
                } else if (item.role == 0 || item.role == 1 || item.role == 11 || item.role == 14) {
                    if (item.name != null && !item.name.isEmpty()) node.setContentDescription(item.name);
                } else {
                    node.setText(item.name);
                }
                if (item.role == 2 && Build.VERSION.SDK_INT >= 28) node.setHeading(true);
                if (accessibilityFocus == id) node.addAction(AccessibilityNodeInfo.ACTION_CLEAR_ACCESSIBILITY_FOCUS);
                else node.addAction(AccessibilityNodeInfo.ACTION_ACCESSIBILITY_FOCUS);
                if (item.canScroll()) {
                    node.setScrollable(true);
                    if (item.current < item.max)
                        node.addAction(AccessibilityNodeInfo.ACTION_SCROLL_FORWARD);
                    if (item.current > item.min)
                        node.addAction(AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD);
                }
                if (!item.disabled() && item.interactive()) {
                    node.addAction(AccessibilityNodeInfo.ACTION_FOCUS);
                    if ((item.role >= 4 && item.role <= 7) || item.role == 13) {
                        node.setClickable(true);
                        node.addAction(AccessibilityNodeInfo.ACTION_CLICK);
                    } else if (item.role == 8) {
                        node.addAction(AccessibilityNodeInfo.ACTION_SET_TEXT);
                    } else if (item.role == 9 && (item.flags & 64) != 0) {
                        node.setScrollable(true);
                        node.addAction(AccessibilityNodeInfo.ACTION_SCROLL_FORWARD);
                        node.addAction(AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD);
                        node.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_SET_PROGRESS);
                    }
                }
                return node;
            }

            @Override public AccessibilityNodeInfo findFocus(int type) {
                if (type == AccessibilityNodeInfo.FOCUS_ACCESSIBILITY)
                    return accessibilityFocus == View.NO_ID ? null : createAccessibilityNodeInfo(accessibilityFocus);
                if (type == AccessibilityNodeInfo.FOCUS_INPUT && hasInputFocus) {
                    Integer id = virtualIds.get(inputFocus);
                    return id == null ? null : createAccessibilityNodeInfo(id);
                }
                return null;
            }

            @Override public List<AccessibilityNodeInfo> findAccessibilityNodeInfosByText(String text, int id) {
                ArrayList<AccessibilityNodeInfo> found = new ArrayList<>();
                if (text == null) return found;
                String query = text.toLowerCase(Locale.ROOT);
                for (int i = 0; i < items.size(); i++) {
                    Item item = items.valueAt(i);
                    int ancestor = item.virtualId;
                    while (ancestor != View.NO_ID && ancestor != id) {
                        Item current = items.get(ancestor);
                        ancestor = current == null ? View.NO_ID : current.parentId;
                    }
                    if (id != View.NO_ID && ancestor != id) continue;
                    if ((item.name != null && item.name.toLowerCase(Locale.ROOT).contains(query))
                            || (item.value != null && item.value.toLowerCase(Locale.ROOT).contains(query))) {
                        found.add(createAccessibilityNodeInfo(item.virtualId));
                    }
                }
                return found;
            }

            @Override public boolean performAction(int id, int action, Bundle arguments) {
                if (id == View.NO_ID) return RustUiAccessibilityView.this.performAccessibilityAction(action, arguments);
                Item item = items.get(id);
                if (item == null || token == 0) return false;
                if (action == AccessibilityNodeInfo.ACTION_ACCESSIBILITY_FOCUS) {
                    if (accessibilityFocus == id) return false;
                    if (accessibilityFocus != View.NO_ID)
                        sendEvent(accessibilityFocus, AccessibilityEvent.TYPE_VIEW_ACCESSIBILITY_FOCUS_CLEARED);
                    accessibilityFocus = id;
                    sendEvent(id, AccessibilityEvent.TYPE_VIEW_ACCESSIBILITY_FOCUSED);
                    return true;
                }
                if (action == AccessibilityNodeInfo.ACTION_CLEAR_ACCESSIBILITY_FOCUS) {
                    if (accessibilityFocus != id) return false;
                    accessibilityFocus = View.NO_ID;
                    sendEvent(id, AccessibilityEvent.TYPE_VIEW_ACCESSIBILITY_FOCUS_CLEARED);
                    return true;
                }
                if (item.canScroll()) {
                    if (action == AccessibilityNodeInfo.ACTION_SCROLL_FORWARD && item.current < item.max) {
                        nativeAccessibilityAction(token, item.id, 5, null, 0);
                        return true;
                    }
                    if (action == AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD && item.current > item.min) {
                        nativeAccessibilityAction(token, item.id, 6, null, 0);
                        return true;
                    }
                    return false;
                }
                if (item.disabled() || !item.interactive()) return false;
                int kind = 0; String text = null; double number = 0;
                if (action == AccessibilityNodeInfo.ACTION_FOCUS) kind = 1;
                else if (action == AccessibilityNodeInfo.ACTION_CLICK
                        && ((item.role >= 4 && item.role <= 7) || item.role == 13)) kind = 2;
                else if (action == AccessibilityNodeInfo.ACTION_SET_TEXT && item.role == 8 && arguments != null) {
                    CharSequence value = arguments.getCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE);
                    if (value == null) return false;
                    kind = 3; text = value.toString();
                } else if (item.role == 9 && (item.flags & 64) != 0) {
                    if (action == AccessibilityNodeInfo.ACTION_SCROLL_FORWARD) kind = 5;
                    else if (action == AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD) kind = 6;
                    else if (action == AccessibilityNodeInfo.AccessibilityAction.ACTION_SET_PROGRESS.getId()
                            && arguments != null && arguments.containsKey(AccessibilityNodeInfo.ACTION_ARGUMENT_PROGRESS_VALUE)) {
                        kind = 4; number = arguments.getFloat(AccessibilityNodeInfo.ACTION_ARGUMENT_PROGRESS_VALUE);
                    }
                }
                if (kind == 0) return false;
                nativeAccessibilityAction(token, item.id, kind, text, number);
                return true;
            }
        }
    }

    private final class RustUiInput extends View {
        private final SpannableStringBuilder editable = new SpannableStringBuilder();
        private long token;
        private long field;
        private long epoch;
        private long sequence;
        private int generation;
        private boolean hasField;
        private boolean obscured;
        private boolean enabled;
        private String committed = "";
        private int committedAnchor;
        private int committedCaret;
        private String composition = "";
        private int compositionAnchor = -1;
        private int compositionCaret = -1;
        private int mutationDepth;
        private final HashSet<Integer> forwardedKeys = new HashSet<>();
        private int lastInsetsVisibility = Integer.MIN_VALUE;
        private int lastVisibleBottom = Integer.MIN_VALUE;
        private int lastContentHeight = Integer.MIN_VALUE;
        private long lastInsetsToken;
        private long lastSystemInsetsToken;
        private int lastSystemLeft = Integer.MIN_VALUE, lastSystemTop = Integer.MIN_VALUE;
        private int lastSystemRight = Integer.MIN_VALUE, lastSystemBottom = Integer.MIN_VALUE;
        private final ViewTreeObserver.OnGlobalLayoutListener insetsListener =
                new ViewTreeObserver.OnGlobalLayoutListener() {
                    @Override public void onGlobalLayout() {
                        reportInsets();
                        if (webViews != null) webViews.refresh();
                    }
                };

        RustUiInput(Context context) {
            super(context);
            setFocusable(true);
            setFocusableInTouchMode(true);
            setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
            setAlpha(0.0f);
            getViewTreeObserver().addOnGlobalLayoutListener(insetsListener);
            setOnApplyWindowInsetsListener(new OnApplyWindowInsetsListener() {
                @Override public WindowInsets onApplyWindowInsets(View view, WindowInsets insets) {
                    post(new Runnable() { @Override public void run() { reportInsets(); }});
                    return insets;
                }
            });
        }

        void removeInsetsListener() {
            ViewTreeObserver observer = getViewTreeObserver();
            if (observer.isAlive()) observer.removeOnGlobalLayoutListener(insetsListener);
        }

        void reportInsets() {
            View surface = getWindow().getDecorView();
            if (token == 0 || surface.getHeight() <= 0) return;
            int[] location = new int[2];
            surface.getLocationOnScreen(location);
            Rect visibleFrame = new Rect();
            surface.getWindowVisibleDisplayFrame(visibleFrame);
            int height = surface.getHeight();
            int bottom = visibleFrame.bottom - location[1];
            int visibility = -1; // Older Android APIs cannot always identify the IME.
            WindowInsets insets = surface.getRootWindowInsets();
            if (Build.VERSION.SDK_INT >= 30 && insets != null) {
                boolean visible = insets.isVisible(WindowInsets.Type.ime());
                visibility = visible ? 1 : 0;
                bottom = visible
                        ? getWindowManager().getCurrentWindowMetrics().getBounds().bottom
                                - insets.getInsets(WindowInsets.Type.ime()).bottom - location[1]
                        : height;
            } else if (insets != null && insets.getSystemWindowInsetBottom() > insets.getStableInsetBottom()) {
                visibility = 1;
            }
            bottom = Math.max(0, Math.min(height, bottom));
            if (insets != null && surface.getWidth() > 0) {
                reportSystemInsets(surface, insets, visibleFrame, location, visibility);
            }
            if (lastInsetsToken != token || lastInsetsVisibility != visibility
                    || lastVisibleBottom != bottom || lastContentHeight != height) {
                lastInsetsToken = token;
                lastInsetsVisibility = visibility;
                lastVisibleBottom = bottom;
                lastContentHeight = height;
                nativeImeInsets(token, visibility, bottom);
            }
        }

        private void reportSystemInsets(View surface, WindowInsets insets, Rect visibleFrame,
                int[] location, int imeVisibility) {
            Rect window;
            int left, top, right, bottom;
            if (Build.VERSION.SDK_INT >= 30) {
                window = getWindowManager().getCurrentWindowMetrics().getBounds();
                Insets bars = insets.getInsets(WindowInsets.Type.systemBars()
                        | WindowInsets.Type.displayCutout());
                left = bars.left; top = bars.top; right = bars.right; bottom = bars.bottom;
            } else {
                int currentLeft = insets.getSystemWindowInsetLeft();
                int currentTop = insets.getSystemWindowInsetTop();
                int currentRight = insets.getSystemWindowInsetRight();
                int currentBottom = insets.getSystemWindowInsetBottom();
                window = new Rect(visibleFrame.left - currentLeft, visibleFrame.top - currentTop,
                        visibleFrame.right + currentRight, visibleFrame.bottom + currentBottom);
                left = currentLeft; top = currentTop; right = currentRight;
                bottom = imeVisibility == 1
                        ? Math.min(currentBottom, insets.getStableInsetBottom()) : currentBottom;
                if (Build.VERSION.SDK_INT >= 28 && insets.getDisplayCutout() != null) {
                    android.view.DisplayCutout cutout = insets.getDisplayCutout();
                    left = Math.max(left, cutout.getSafeInsetLeft());
                    top = Math.max(top, cutout.getSafeInsetTop());
                    right = Math.max(right, cutout.getSafeInsetRight());
                    bottom = Math.max(bottom, cutout.getSafeInsetBottom());
                }
            }
            int width = surface.getWidth(), height = surface.getHeight();
            int safeLeft = Math.max(0, Math.min(width, window.left + left - location[0]));
            int safeTop = Math.max(0, Math.min(height, window.top + top - location[1]));
            int safeRight = Math.max(0, Math.min(width,
                    location[0] + width - (window.right - right)));
            int safeBottom = Math.max(0, Math.min(height,
                    location[1] + height - (window.bottom - bottom)));
            if (lastSystemInsetsToken != token || lastSystemLeft != safeLeft
                    || lastSystemTop != safeTop || lastSystemRight != safeRight
                    || lastSystemBottom != safeBottom) {
                lastSystemInsetsToken = token;
                lastSystemLeft = safeLeft; lastSystemTop = safeTop;
                lastSystemRight = safeRight; lastSystemBottom = safeBottom;
                nativeSystemInsets(token, safeLeft, safeTop, safeRight, safeBottom);
            }
        }

        @Override public boolean onCheckIsTextEditor() { return enabled && hasField; }

        @Override public InputConnection onCreateInputConnection(EditorInfo info) {
            if (!enabled || !hasField || token == 0) return null;
            info.inputType = InputType.TYPE_CLASS_TEXT | (obscured
                    ? InputType.TYPE_TEXT_VARIATION_PASSWORD | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
                    : InputType.TYPE_TEXT_FLAG_CAP_SENTENCES);
            info.imeOptions = EditorInfo.IME_ACTION_DONE | EditorInfo.IME_FLAG_NO_EXTRACT_UI;
            if (obscured && android.os.Build.VERSION.SDK_INT >= 26) {
                info.imeOptions |= EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING;
            }
            info.initialSelStart = Math.max(0, Selection.getSelectionStart(editable));
            info.initialSelEnd = Math.max(0, Selection.getSelectionEnd(editable));
            return new RustUiConnection(generation);
        }

        void setEnabledForEditor(boolean value) {
            if (enabled == value) return;
            enabled = value;
            InputMethodManager imm = (InputMethodManager) getSystemService(Context.INPUT_METHOD_SERVICE);
            if (value) {
                requestFocus();
                if (imm != null && hasField) {
                    imm.restartInput(this);
                    showKeyboard(imm);
                }
            } else {
                if (imm != null) imm.hideSoftInputFromWindow(getWindowToken(), 0);
                clearFocus();
                clearField();
                if (previousFocus != null && previousFocus.isAttachedToWindow()) previousFocus.requestFocus();
            }
        }

        void clearField() {
            generation++;
            hasField = false;
            field = 0;
            epoch = 0;
            sequence = 0;
            forwardedKeys.clear();
            committed = "";
            committedAnchor = committedCaret = 0;
            composition = "";
            compositionAnchor = compositionCaret = -1;
            editable.clear();
            BaseInputConnection.removeComposingSpans(editable);
            Selection.setSelection(editable, 0);
        }

        void dispose() {
            if (enabled) setEnabledForEditor(false);
            token = 0;
            clearField();
        }

        private void showKeyboard(InputMethodManager imm) {
            post(new Runnable() { @Override public void run() {
                if (enabled && hasField && token != 0) {
                    imm.showSoftInput(RustUiInput.this, InputMethodManager.SHOW_IMPLICIT);
                }
            }});
        }

        void showIme() {
            if (token == 0 || !enabled || !hasField) return;
            if (!isFocused()) requestFocus();
            InputMethodManager imm = (InputMethodManager) getSystemService(Context.INPUT_METHOD_SERVICE);
            if (imm != null) showKeyboard(imm);
        }

        void sync(long incomingField, String text, int anchor, int caret, long acknowledged, long incomingEpoch, boolean password) {
            if (token == 0 || text == null) return;
            boolean hadField = hasField;
            boolean fieldChanged = !hasField || field != incomingField || epoch != incomingEpoch || obscured != password;
            if (!fieldChanged && acknowledged < sequence) return;
            anchor = boundary(text, anchor);
            caret = boundary(text, caret);
            if (fieldChanged) {
                clearField();
                hasField = true;
                field = incomingField;
                obscured = password;
                epoch = incomingEpoch;
                sequence = acknowledged;
            } else if (text.equals(committed) && anchor == committedAnchor && caret == committedCaret) {
                // Identical committed snapshots are normal during an active composition.
                return;
            }
            if (fieldChanged || !text.equals(committed)) {
                editable.replace(0, editable.length(), text);
                BaseInputConnection.removeComposingSpans(editable);
                composition = "";
                compositionAnchor = compositionCaret = -1;
            }
            committed = text;
            committedAnchor = anchor;
            committedCaret = caret;
            int composingStart = BaseInputConnection.getComposingSpanStart(editable);
            int composingEnd = BaseInputConnection.getComposingSpanEnd(editable);
            int expandedAnchor = expandOffset(anchor, composingStart, composingEnd);
            int expandedCaret = expandOffset(caret, composingStart, composingEnd);
            Selection.setSelection(editable, expandedAnchor, expandedCaret);
            InputMethodManager imm = (InputMethodManager) getSystemService(Context.INPUT_METHOD_SERVICE);
            if (imm != null && enabled) {
                if (fieldChanged) {
                    imm.restartInput(this);
                    if (!hadField) showKeyboard(imm);
                }
                updateSelection(imm);
            }
        }

        private int expandOffset(int offset, int start, int end) {
            if (start < 0 || end < start) return Math.min(offset, editable.length());
            return Math.min(editable.length(), offset > start ? offset + end - start : offset);
        }

        private int boundary(CharSequence text, int value) {
            int index = Math.max(0, Math.min(value, text.length()));
            if (index > 0 && index < text.length()
                    && Character.isHighSurrogate(text.charAt(index - 1))
                    && Character.isLowSurrogate(text.charAt(index))) index--;
            return index;
        }

        private int committedOffset(int offset, int start, int end) {
            if (start < 0 || end < start) return Math.max(0, offset);
            if (offset <= start) return Math.max(0, offset);
            if (offset < end) return start;
            return offset - (end - start);
        }

        private void publish() {
            if (token == 0 || !enabled || !hasField) return;
            String full = editable.toString();
            int start = BaseInputConnection.getComposingSpanStart(editable);
            int end = BaseInputConnection.getComposingSpanEnd(editable);
            if (start < 0 || end < start || end > full.length()) { start = -1; end = -1; }
            String next = start < 0 ? full : full.substring(0, start) + full.substring(end);
            int selectionAnchor = Math.max(0, Selection.getSelectionStart(editable));
            int selectionCaret = Math.max(0, Selection.getSelectionEnd(editable));
            int nextAnchor = boundary(next, committedOffset(selectionAnchor, start, end));
            int nextCaret = boundary(next, committedOffset(selectionCaret, start, end));
            String nextComposition = start < 0 ? "" : full.substring(start, end);
            int nextCompAnchor = start >= 0 && selectionAnchor >= start && selectionAnchor <= end
                    ? selectionAnchor - start : -1;
            int nextCompCaret = start >= 0 && selectionCaret >= start && selectionCaret <= end
                    ? selectionCaret - start : -1;
            if (nextCompAnchor >= 0) nextCompAnchor = boundary(nextComposition, nextCompAnchor);
            if (nextCompCaret >= 0) nextCompCaret = boundary(nextComposition, nextCompCaret);
            boolean changedText = !committed.equals(next);
            boolean changedSelection = nextAnchor != committedAnchor || nextCaret != committedCaret;
            boolean changedComposition = !composition.equals(nextComposition)
                    || compositionAnchor != nextCompAnchor || compositionCaret != nextCompCaret;
            if (!changedText && !changedSelection && !changedComposition) return;
            sequence++;
            if (changedText) {
                int prefix = 0;
                while (prefix < committed.length() && prefix < next.length()) {
                    int oldCodePoint = Character.codePointAt(committed, prefix);
                    int newCodePoint = Character.codePointAt(next, prefix);
                    if (oldCodePoint != newCodePoint) break;
                    prefix += Character.charCount(oldCodePoint);
                }
                int oldEnd = committed.length();
                int newEnd = next.length();
                while (oldEnd > prefix && newEnd > prefix) {
                    int oldCodePoint = Character.codePointBefore(committed, oldEnd);
                    int newCodePoint = Character.codePointBefore(next, newEnd);
                    if (oldCodePoint != newCodePoint) break;
                    oldEnd -= Character.charCount(oldCodePoint);
                    newEnd -= Character.charCount(newCodePoint);
                }
                nativeImeEdit(token, field, epoch, sequence, 1, committed, next,
                        next.substring(prefix, newEnd), prefix, oldEnd, nextAnchor, nextCaret);
            } else if (changedSelection) {
                nativeImeEdit(token, field, epoch, sequence, 2, committed, next, "", 0, 0,
                        nextAnchor, nextCaret);
            }
            // Replacements clear the Rust editor's preedit; republish an
            // unchanged composition when an edit outside that span occurs.
            if (changedComposition || (changedText && !nextComposition.isEmpty())) {
                nativeImePreedit(token, field, epoch, sequence, nextComposition, nextCompAnchor, nextCompCaret);
            }
            committed = next;
            committedAnchor = nextAnchor;
            committedCaret = nextCaret;
            composition = nextComposition;
            compositionAnchor = nextCompAnchor;
            compositionCaret = nextCompCaret;
            InputMethodManager imm = (InputMethodManager) getSystemService(Context.INPUT_METHOD_SERVICE);
            if (imm != null) updateSelection(imm);
        }

        private void updateSelection(InputMethodManager imm) {
            imm.updateSelection(this, Math.max(0, Selection.getSelectionStart(editable)),
                    Math.max(0, Selection.getSelectionEnd(editable)),
                    BaseInputConnection.getComposingSpanStart(editable),
                    BaseInputConnection.getComposingSpanEnd(editable));
        }

        @Override public boolean onKeyDown(int code, KeyEvent event) { return key(event) || super.onKeyDown(code, event); }
        @Override public boolean onKeyUp(int code, KeyEvent event) { return key(event) || super.onKeyUp(code, event); }

        private boolean key(KeyEvent event) {
            if (!enabled || !hasField || token == 0) return false;
            int code = event.getKeyCode();
            if (code == KeyEvent.KEYCODE_BACK || code == KeyEvent.KEYCODE_VOLUME_UP || code == KeyEvent.KEYCODE_VOLUME_DOWN) return false;
            if (event.getAction() == KeyEvent.ACTION_UP) {
                if (forwardedKeys.remove(code)) {
                    nativeImeKey(token, field, epoch, code, event.getAction(), event.getMetaState());
                }
                return true;
            }
            if (event.getAction() != KeyEvent.ACTION_DOWN) return false;
            RustUiConnection connection = new RustUiConnection(generation);
            if (event.isCtrlPressed() || event.isAltPressed() || event.isMetaPressed()) {
                forwardedKeys.add(code);
                nativeImeKey(token, field, epoch, code, event.getAction(), event.getMetaState());
                return true;
            }
            if (code == KeyEvent.KEYCODE_DEL || code == KeyEvent.KEYCODE_FORWARD_DEL) {
                int anchor = Math.max(0, Selection.getSelectionStart(editable));
                int caret = Math.max(0, Selection.getSelectionEnd(editable));
                if (anchor != caret) return connection.commitText("", 1);
                return connection.deleteSurroundingTextInCodePoints(
                        code == KeyEvent.KEYCODE_DEL ? 1 : 0, code == KeyEvent.KEYCODE_FORWARD_DEL ? 1 : 0);
            }
            if (code == KeyEvent.KEYCODE_DPAD_LEFT || code == KeyEvent.KEYCODE_DPAD_RIGHT
                    || code == KeyEvent.KEYCODE_MOVE_HOME || code == KeyEvent.KEYCODE_MOVE_END) {
                int anchor = Math.max(0, Selection.getSelectionStart(editable));
                int caret = Math.max(0, Selection.getSelectionEnd(editable));
                int next = !event.isShiftPressed() && anchor != caret && code == KeyEvent.KEYCODE_DPAD_LEFT
                        ? Math.min(anchor, caret) : !event.isShiftPressed() && anchor != caret && code == KeyEvent.KEYCODE_DPAD_RIGHT
                        ? Math.max(anchor, caret) : code == KeyEvent.KEYCODE_MOVE_HOME ? 0 : code == KeyEvent.KEYCODE_MOVE_END
                        ? editable.length() : code == KeyEvent.KEYCODE_DPAD_LEFT
                        ? Character.offsetByCodePoints(editable, caret, caret > 0 ? -1 : 0)
                        : Character.offsetByCodePoints(editable, caret, caret < editable.length() ? 1 : 0);
                return connection.setSelection(event.isShiftPressed() ? anchor : next, next);
            }
            int unicode = event.getUnicodeChar();
            if (unicode > 0 && Character.isValidCodePoint(unicode) && !Character.isISOControl(unicode)) {
                return connection.commitText(new String(Character.toChars(unicode)), 1);
            }
            forwardedKeys.add(code);
            nativeImeKey(token, field, epoch, code, event.getAction(), event.getMetaState());
            return true;
        }

        private final class RustUiConnection extends BaseInputConnection {
            private final int connectionGeneration;
            RustUiConnection(int generation) { super(RustUiInput.this, true); connectionGeneration = generation; }
            private boolean valid() { return token != 0 && enabled && hasField && generation == connectionGeneration; }
            @Override public android.text.Editable getEditable() { return editable; }

            private void finishMutation() {
                if (--mutationDepth == 0) publish();
            }
            @Override public boolean setComposingText(CharSequence text, int cursor) {
                if (!valid()) return false;
                mutationDepth++;
                try { return super.setComposingText(text, cursor); }
                finally { finishMutation(); }
            }
            @Override public boolean setComposingRegion(int start, int end) {
                if (!valid()) return false;
                mutationDepth++;
                try { return super.setComposingRegion(boundary(editable, start), boundary(editable, end)); }
                finally { finishMutation(); }
            }
            @Override public boolean finishComposingText() {
                if (!valid()) return false;
                mutationDepth++;
                try { return super.finishComposingText(); }
                finally { finishMutation(); }
            }
            @Override public boolean commitText(CharSequence text, int cursor) {
                if (!valid()) return false;
                mutationDepth++;
                try { return super.commitText(text, cursor); }
                finally { finishMutation(); }
            }
            @Override public boolean setSelection(int anchor, int caret) {
                if (!valid()) return false;
                mutationDepth++;
                try { return super.setSelection(boundary(editable, anchor), boundary(editable, caret)); }
                finally { finishMutation(); }
            }
            @Override public boolean deleteSurroundingText(int before, int after) {
                int a = Math.max(0, Selection.getSelectionStart(editable));
                int b = Math.max(0, Selection.getSelectionEnd(editable));
                int low = Math.min(a, b), high = Math.max(a, b);
                int composingStart = BaseInputConnection.getComposingSpanStart(editable);
                int composingEnd = BaseInputConnection.getComposingSpanEnd(editable);
                if (composingStart >= 0 && composingEnd >= composingStart) {
                    low = Math.min(low, composingStart);
                    high = Math.max(high, composingEnd);
                }
                int begin = boundary(editable, Math.max(0, low - Math.max(0, before)));
                int finish = Math.min(editable.length(), high + Math.max(0, after));
                if (finish > 0 && finish < editable.length()
                        && Character.isHighSurrogate(editable.charAt(finish - 1))
                        && Character.isLowSurrogate(editable.charAt(finish))) finish++;
                final int safeBefore = low - begin, safeAfter = finish - high;
                if (!valid()) return false;
                mutationDepth++;
                try { return super.deleteSurroundingText(safeBefore, safeAfter); }
                finally { finishMutation(); }
            }
            @Override public boolean deleteSurroundingTextInCodePoints(int before, int after) {
                if (!valid()) return false;
                mutationDepth++;
                try { return super.deleteSurroundingTextInCodePoints(before, after); }
                finally { finishMutation(); }
            }
            @Override public boolean sendKeyEvent(KeyEvent event) { return valid() && key(event); }
            @Override public boolean performEditorAction(int actionCode) {
                if (!valid()) return false;
                int code = actionCode == EditorInfo.IME_ACTION_NEXT ? KeyEvent.KEYCODE_TAB : KeyEvent.KEYCODE_ENTER;
                nativeImeKey(token, field, epoch, code, KeyEvent.ACTION_DOWN, 0);
                nativeImeKey(token, field, epoch, code, KeyEvent.ACTION_UP, 0);
                return true;
            }
        }
    }
}
