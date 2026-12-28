package org.github.gamelauncher.app;

import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.Rect;

import com.google.android.gms.tasks.Tasks;
import com.google.mlkit.vision.common.InputImage;
import com.google.mlkit.vision.text.Text;
import com.google.mlkit.vision.text.TextRecognition;
import com.google.mlkit.vision.text.TextRecognizer;
import com.google.mlkit.vision.text.chinese.ChineseTextRecognizerOptions;
import com.google.mlkit.vision.text.japanese.JapaneseTextRecognizerOptions;
import com.google.mlkit.vision.text.korean.KoreanTextRecognizerOptions;
import com.google.mlkit.vision.text.latin.TextRecognizerOptions;

import java.util.ArrayList;
import java.util.Collections;
import java.util.Comparator;
import java.util.List;
import java.util.Locale;
import java.util.concurrent.TimeUnit;

/**
 * Offline OCR shared by the Flutter launcher and the launcher-owned Wine UI.
 * All recognizers are bundled in the APK, so recognition never downloads or
 * uploads image pixels at runtime.
 */
public final class ScreenTranslationLocalOcr {
    private static final int MAX_IMAGE_BYTES = 4 * 1024 * 1024;
    private static final int MAX_TEXT_CHARS = 4000;
    private static final int OCR_TIMEOUT_SECONDS = 20;

    private ScreenTranslationLocalOcr() {}

    public static final class LocalOcrException extends Exception {
        public final String code;

        public LocalOcrException(String code, String message) {
            super(message);
            this.code = code;
        }
    }

    public static final class Capability {
        public final String engine;
        public final String requestedLanguage;
        public final List<String> bundledScripts;

        private Capability(String requestedLanguage) {
            this.engine = "ml-kit-bundled-text-recognition-v2";
            this.requestedLanguage = requestedLanguage;
            this.bundledScripts = Collections.unmodifiableList(
                java.util.Arrays.asList("latin", "chinese", "japanese", "korean")
            );
        }
    }

    public static final class Region {
        public final int x;
        public final int y;
        public final int width;
        public final int height;
        public final String text;
        public final float confidence;

        private Region(Rect bounds, String text, Float confidence) {
            this.x = bounds.left;
            this.y = bounds.top;
            this.width = bounds.width();
            this.height = bounds.height();
            this.text = limit(text, MAX_TEXT_CHARS);
            this.confidence = confidence == null
                ? 0.0f
                : clampUnit(confidence.floatValue());
        }
    }

    public static final class Result {
        public final String engine;
        public final String script;
        public final int imageWidth;
        public final int imageHeight;
        public final List<Region> regions;

        private Result(
            String script,
            int imageWidth,
            int imageHeight,
            List<Region> regions
        ) {
            this.engine = "ml-kit-bundled-text-recognition-v2";
            this.script = script;
            this.imageWidth = imageWidth;
            this.imageHeight = imageHeight;
            this.regions = Collections.unmodifiableList(
                new ArrayList<Region>(regions)
            );
        }
    }

    public static Capability capability(String sourceLanguage)
        throws LocalOcrException {
        String normalized = normalizeLanguage(sourceLanguage);
        scriptCandidates(normalized);
        return new Capability(normalized);
    }

    public static Result recognizeJpeg(
        byte[] jpeg,
        String sourceLanguage,
        int maxRegions
    ) throws LocalOcrException {
        if (jpeg == null || jpeg.length == 0 || jpeg.length > MAX_IMAGE_BYTES) {
            throw new LocalOcrException(
                "local_ocr_image_invalid",
                "OCR image is empty or exceeds 4 MiB."
            );
        }
        Bitmap bitmap = BitmapFactory.decodeByteArray(jpeg, 0, jpeg.length);
        if (bitmap == null || bitmap.getWidth() <= 0 || bitmap.getHeight() <= 0) {
            throw new LocalOcrException(
                "local_ocr_image_invalid",
                "OCR image could not be decoded."
            );
        }
        try {
            return recognizeBitmap(
                bitmap,
                normalizeLanguage(sourceLanguage),
                Math.max(1, Math.min(32, maxRegions))
            );
        } finally {
            bitmap.recycle();
        }
    }

    private static Result recognizeBitmap(
        Bitmap bitmap,
        String sourceLanguage,
        int maxRegions
    ) throws LocalOcrException {
        List<String> scripts = scriptCandidates(sourceLanguage);
        Result best = null;
        int bestScore = -1;
        for (String script : scripts) {
            Result candidate = recognizeScript(bitmap, script, maxRegions);
            int score = recognitionScore(candidate);
            if (score > bestScore) {
                best = candidate;
                bestScore = score;
            }
        }
        if (best == null || best.regions.isEmpty()) {
            throw new LocalOcrException(
                "local_ocr_empty",
                "Bundled OCR did not find text with bounding boxes."
            );
        }
        return best;
    }

    private static Result recognizeScript(
        Bitmap bitmap,
        String script,
        int maxRegions
    ) throws LocalOcrException {
        TextRecognizer recognizer = recognizer(script);
        try {
            Text recognized = Tasks.await(
                recognizer.process(InputImage.fromBitmap(bitmap, 0)),
                OCR_TIMEOUT_SECONDS,
                TimeUnit.SECONDS
            );
            ArrayList<Region> regions = new ArrayList<Region>();
            for (Text.TextBlock block : recognized.getTextBlocks()) {
                for (Text.Line line : block.getLines()) {
                    if (regions.size() >= maxRegions) break;
                    Rect bounds = line.getBoundingBox();
                    String value = line.getText() == null
                        ? ""
                        : line.getText().trim();
                    if (bounds == null || bounds.width() <= 0 ||
                        bounds.height() <= 0 || value.length() == 0) {
                        continue;
                    }
                    regions.add(new Region(bounds, value, line.getConfidence()));
                }
                if (regions.size() >= maxRegions) break;
            }
            Collections.sort(
                regions,
                new Comparator<Region>() {
                    @Override
                    public int compare(Region left, Region right) {
                        int vertical = Integer.compare(left.y, right.y);
                        return vertical != 0
                            ? vertical
                            : Integer.compare(left.x, right.x);
                    }
                }
            );
            return new Result(
                script,
                bitmap.getWidth(),
                bitmap.getHeight(),
                regions
            );
        } catch (java.util.concurrent.TimeoutException error) {
            throw new LocalOcrException(
                "local_ocr_failed",
                "Bundled OCR timed out."
            );
        } catch (InterruptedException error) {
            Thread.currentThread().interrupt();
            throw new LocalOcrException(
                "local_ocr_cancelled",
                "Bundled OCR was cancelled."
            );
        } catch (Exception error) {
            throw new LocalOcrException(
                "local_ocr_failed",
                "Bundled OCR failed."
            );
        } finally {
            recognizer.close();
        }
    }

    private static TextRecognizer recognizer(String script)
        throws LocalOcrException {
        if ("chinese".equals(script)) {
            return TextRecognition.getClient(
                new ChineseTextRecognizerOptions.Builder().build()
            );
        }
        if ("japanese".equals(script)) {
            return TextRecognition.getClient(
                new JapaneseTextRecognizerOptions.Builder().build()
            );
        }
        if ("korean".equals(script)) {
            return TextRecognition.getClient(
                new KoreanTextRecognizerOptions.Builder().build()
            );
        }
        if ("latin".equals(script)) {
            return TextRecognition.getClient(TextRecognizerOptions.DEFAULT_OPTIONS);
        }
        throw new LocalOcrException(
            "local_ocr_language_unavailable",
            "No bundled OCR model matches the requested language."
        );
    }

    private static List<String> scriptCandidates(String sourceLanguage)
        throws LocalOcrException {
        if ("auto".equals(sourceLanguage) || sourceLanguage.length() == 0) {
            return java.util.Arrays.asList(
                "japanese",
                "chinese",
                "korean",
                "latin"
            );
        }
        if (containsAny(sourceLanguage, "ja", "jp", "japanese", "日语", "日文")) {
            return Collections.singletonList("japanese");
        }
        if (containsAny(
            sourceLanguage,
            "zh",
            "chinese",
            "中文",
            "汉语",
            "漢語"
        )) {
            return Collections.singletonList("chinese");
        }
        if (containsAny(sourceLanguage, "ko", "kr", "korean", "韩语", "韓語")) {
            return Collections.singletonList("korean");
        }
        if (containsAny(
            sourceLanguage,
            "en",
            "english",
            "latin",
            "英语",
            "英語",
            "fr",
            "de",
            "es",
            "pt",
            "it"
        )) {
            return Collections.singletonList("latin");
        }
        throw new LocalOcrException(
            "local_ocr_language_unavailable",
            "No bundled OCR model matches the requested language."
        );
    }

    private static int recognitionScore(Result result) {
        int score = result.regions.size() * 4;
        for (Region region : result.regions) {
            for (int index = 0; index < region.text.length(); index++) {
                if (!Character.isWhitespace(region.text.charAt(index))) score++;
            }
        }
        return score;
    }

    private static String normalizeLanguage(String value) {
        if (value == null) return "auto";
        String normalized = value.trim().toLowerCase(Locale.US);
        return normalized.length() == 0 ? "auto" : normalized;
    }

    private static boolean containsAny(String value, String... needles) {
        for (String needle : needles) {
            if (value.equals(needle) || value.startsWith(needle + "-") ||
                value.contains(needle)) {
                return true;
            }
        }
        return false;
    }

    private static String limit(String value, int maximum) {
        if (value == null) return "";
        String normalized = value.trim();
        return normalized.length() <= maximum
            ? normalized
            : normalized.substring(0, maximum);
    }

    private static float clampUnit(float value) {
        if (Float.isNaN(value) || Float.isInfinite(value)) return 0.0f;
        return Math.max(0.0f, Math.min(1.0f, value));
    }
}
