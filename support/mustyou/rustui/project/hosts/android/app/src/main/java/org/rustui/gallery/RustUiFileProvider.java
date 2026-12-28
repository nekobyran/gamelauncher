package org.rustui.gallery;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.content.res.AssetFileDescriptor;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.Environment;
import android.os.ParcelFileDescriptor;
import android.provider.OpenableColumns;

import java.io.File;
import java.io.FileNotFoundException;
import java.io.IOException;
import java.util.ArrayList;

/**
 * Read-only content provider used when the system chooses our app as the
 * source of a game or ROM for an external launcher such as PPSSPP. Only files
 * below the app, cache and shared-storage roots are exposed.
 */
public final class RustUiFileProvider extends ContentProvider {
    private File[] approvedRoots() {
        ArrayList<File> roots = new ArrayList<>();
        addRoot(roots, getContext().getFilesDir());
        addRoot(roots, getContext().getCacheDir());
        try {
            addRoot(roots, getContext().getExternalFilesDir(null));
        } catch (Throwable ignored) {
        }
        try {
            addRoot(roots, getContext().getExternalCacheDir());
        } catch (Throwable ignored) {
        }
        try {
            addRoot(roots, Environment.getExternalStorageDirectory());
        } catch (Throwable ignored) {
        }
        return roots.toArray(new File[0]);
    }

    private static void addRoot(ArrayList<File> roots, File root) {
        if (root == null) return;
        try {
            roots.add(root.getCanonicalFile());
        } catch (IOException ignored) {
        }
    }

    private File resolve(Uri uri) throws FileNotFoundException {
        if (uri == null || !"content".equals(uri.getScheme())) {
            throw new FileNotFoundException("Unsupported URI scheme");
        }
        String path = uri.getPath();
        if (path == null || path.isEmpty()) {
            throw new FileNotFoundException("Missing shared path");
        }
        try {
            File requested = new File(path).getCanonicalFile();
            for (File root : approvedRoots()) {
                String prefix = root.getAbsolutePath() + File.separator;
                if (requested.getAbsolutePath().startsWith(prefix) && requested.isFile()) {
                    return requested;
                }
            }
        } catch (IOException error) {
            throw new FileNotFoundException("Unable to resolve shared file");
        }
        throw new FileNotFoundException("Shared path is outside approved roots");
    }

    @Override
    public boolean onCreate() {
        return true;
    }

    @Override
    public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        if (mode != null && !"r".equals(mode)) {
            throw new FileNotFoundException("Read-only provider");
        }
        return ParcelFileDescriptor.open(resolve(uri), ParcelFileDescriptor.MODE_READ_ONLY);
    }

    @Override
    public AssetFileDescriptor openAssetFile(Uri uri, String mode) throws FileNotFoundException {
        ParcelFileDescriptor descriptor = openFile(uri, mode);
        return descriptor == null
                ? null
                : new AssetFileDescriptor(descriptor, 0, AssetFileDescriptor.UNKNOWN_LENGTH);
    }

    @Override
    public String getType(Uri uri) {
        return "application/octet-stream";
    }

    @Override
    public Cursor query(Uri uri, String[] projection, String selection,
            String[] selectionArgs, String sortOrder) {
        try {
            File file = resolve(uri);
            String[] columns = projection != null
                    ? projection
                    : new String[] {OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE};
            MatrixCursor cursor = new MatrixCursor(columns, 1);
            Object[] row = new Object[columns.length];
            for (int index = 0; index < columns.length; index++) {
                if (OpenableColumns.DISPLAY_NAME.equals(columns[index])) {
                    row[index] = file.getName();
                } else if (OpenableColumns.SIZE.equals(columns[index])) {
                    row[index] = file.length();
                }
            }
            cursor.addRow(row);
            return cursor;
        } catch (FileNotFoundException error) {
            return null;
        }
    }

    @Override
    public Uri insert(Uri uri, ContentValues values) {
        throw new UnsupportedOperationException("Read-only provider");
    }

    @Override
    public int delete(Uri uri, String selection, String[] selectionArgs) {
        throw new UnsupportedOperationException("Read-only provider");
    }

    @Override
    public int update(Uri uri, ContentValues values, String selection, String[] selectionArgs) {
        throw new UnsupportedOperationException("Read-only provider");
    }
}
