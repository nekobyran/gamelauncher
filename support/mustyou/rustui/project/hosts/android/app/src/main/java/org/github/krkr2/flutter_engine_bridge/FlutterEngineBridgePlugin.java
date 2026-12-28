package org.github.krkr2.flutter_engine_bridge;

import android.content.Context;
import android.graphics.PixelFormat;
import android.media.Image;
import android.media.ImageReader;
import android.view.Surface;
import java.nio.ByteBuffer;

/**
 * Thin JNI shim for the bundled Android KRKR engine_api library.
 *
 * The library exports the Flutter plugin's nativeSetApplicationContext symbol
 * which stores the process Application Context for Android storage lookups.
 * This class keeps the exact package/class and native method naming so the
 * existing exported symbol resolves without adding Flutter dependencies.
 */
public final class FlutterEngineBridgePlugin {
    private static ImageReader krkrSurfaceReader;
    private static Surface krkrSurface;
    private static boolean krkrFrameLogged;
    private static Context krkrContext;

    private FlutterEngineBridgePlugin() {}

    public static void prepare(Context context) {
        krkrContext = context;
        System.loadLibrary("engine_api");
        nativeSetApplicationContext(context);
    }

    public static synchronized String prepareSurface(int width, int height) {
        if (width <= 0 || height <= 0) {
            return "invalid KRKR surface size: " + width + "x" + height;
        }
        try {
            detachSurface();
            ImageReader reader = ImageReader.newInstance(
                    width, height, PixelFormat.RGBA_8888, 2);
            Surface surface = reader.getSurface();
            krkrSurfaceReader = reader;
            krkrSurface = surface;
            nativeSetSurface(surface, width, height);
            return "";
        } catch (Throwable error) {
            try {
                detachSurface();
            } catch (Throwable ignored) {
            }
            return "cannot create KRKR ImageReader: " + error;
        }
    }

    public static synchronized void detachSurface() {
        if (krkrSurface == null && krkrSurfaceReader == null) {
            return;
        }
        krkrFrameLogged = false;
        nativeDetachSurface();
        if (krkrSurface != null) {
            krkrSurface.release();
            krkrSurface = null;
        }
        if (krkrSurfaceReader != null) {
            krkrSurfaceReader.close();
            krkrSurfaceReader = null;
        }
    }

    public static synchronized int readLatestFrame(ByteBuffer destination) {
        if (krkrSurfaceReader == null || destination == null) {
            return -1;
        }
        Image image = null;
        try {
            image = krkrSurfaceReader.acquireLatestImage();
            if (image == null) {
                return 0;
            }
            Image.Plane[] planes = image.getPlanes();
            if (planes.length == 0) {
                return -2;
            }
            Image.Plane plane = planes[0];
            ByteBuffer source = plane.getBuffer();
            int width = image.getWidth();
            int height = image.getHeight();
            int rowBytes = width * 4;
            int rowStride = plane.getRowStride();
            int pixelStride = plane.getPixelStride();
            if (!krkrFrameLogged) {
                krkrFrameLogged = true;
                android.util.Log.i(
                        "mustyou-krkr",
                        "frame image=" + width + "x" + height
                                + " rowStride=" + rowStride
                                + " pixelStride=" + pixelStride
                                + " bufferPosition=" + source.position()
                                + " bufferLimit=" + source.limit()
                                + " bufferCapacity=" + source.capacity()
                                + " crop=" + image.getCropRect());
            }
            if (pixelStride != 4 || rowStride < rowBytes) {
                return -3;
            }
            int required = rowBytes * height;
            if (destination.capacity() < required) {
                return -4;
            }
            destination.clear();
            ByteBuffer row = source.duplicate();
            int base = source.position();
            int limit = source.limit();
            for (int y = 0; y < height; y++) {
                int rowStart = base + y * rowStride;
                int rowEnd = rowStart + rowBytes;
                if (rowStart < base || rowEnd > limit) {
                    return -5;
                }
                row.limit(rowEnd);
                row.position(rowStart);
                destination.put(row);
            }
            destination.flip();
            return 1;
        } catch (Throwable error) {
            android.util.Log.e("mustyou-krkr", "ImageReader frame readback failed", error);
            return -6;
        } finally {
            if (image != null) {
                image.close();
            }
        }
    }

    private static native void nativeSetApplicationContext(Context context);

    private static native void nativeSetSurface(Surface surface, int width, int height);

    private static native void nativeDetachSurface();
}
