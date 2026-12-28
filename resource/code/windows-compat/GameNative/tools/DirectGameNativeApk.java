import com.android.zipflinger.BytesSource;
import com.android.zipflinger.Entry;
import com.android.zipflinger.LargeFileSource;
import com.android.zipflinger.ZipArchive;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;
import java.util.Map;
import java.util.zip.Deflater;

// Uses Android Gradle Plugin Zipflinger (Apache-2.0):
// https://android.googlesource.com/platform/tools/base/+/studio-main/zipflinger/
public final class DirectGameNativeApk {
    public static void main(String[] args) throws Exception {
        if (args.length == 4 && args[0].equals("--store-expanding-assets")) {
            String prefix = "assets/gamelaucher_packed_game/game/";
            Path apk = Path.of(args[1]);
            Path root = Path.of(args[2]).toAbsolutePath().normalize();
            List<String> paths = Files.readAllLines(Path.of(args[3]), StandardCharsets.UTF_8);
            Map<String, Entry> entries = ZipArchive.listEntries(apk);
            for (String relative : paths) {
                Path source = root.resolve(relative).normalize();
                Entry entry = entries.get(prefix + relative);
                if (relative.isEmpty() || !source.startsWith(root) || !Files.isRegularFile(source)
                        || entry == null || entry.getCompressionFlag() != 8
                        || entry.getCompressedSize() < entry.getUncompressedSize()
                        || Files.size(source) != entry.getUncompressedSize()) {
                    throw new IllegalArgumentException("Invalid expanding game asset: " + relative);
                }
            }
            try (ZipArchive zip = new ZipArchive(apk)) {
                for (String relative : paths) zip.delete(prefix + relative);
                for (String relative : paths) {
                    Path source = root.resolve(relative).normalize();
                    zip.add(new LargeFileSource(source, null, prefix + relative, Deflater.NO_COMPRESSION));
                }
            }
            return;
        }
        if (args.length == 3 && args[0].equals("--replace-manifest")) {
            String name = "assets/gamelaucher_packed_game/manifest.json";
            Path apk = Path.of(args[1]);
            var entry = ZipArchive.listEntries(apk).get(name);
            if (entry == null) throw new IllegalArgumentException("APK is missing packed manifest");
            int method = entry.getCompressionFlag();
            if (method != 0 && method != 8) throw new IllegalArgumentException("Unsupported manifest compression");
            try (ZipArchive zip = new ZipArchive(apk)) {
                zip.delete(name);
                zip.add(new BytesSource(Path.of(args[2]), name,
                        method == 0 ? Deflater.NO_COMPRESSION : Deflater.DEFAULT_COMPRESSION));
            }
            return;
        }
        if (args.length != 3) throw new IllegalArgumentException("Expected APK, Box64, and license paths");
        String openXr = "lib/arm64-v8a/libopenxr_loader.so";
        String box64 = "lib/arm64-v8a/libbox64.so";
        String license = "assets/licenses/Box64-MIT.txt";
        try (ZipArchive zip = new ZipArchive(Path.of(args[0]))) {
            if (zip.listEntries().contains(openXr)) zip.delete(openXr);
            if (!args[1].equals("-")) {
                if (!zip.listEntries().contains(box64)) throw new IllegalArgumentException("APK is missing Box64");
                zip.delete(box64);
                if (zip.listEntries().contains(license)) zip.delete(license);
                BytesSource translator = new BytesSource(Path.of(args[1]), box64, Deflater.DEFAULT_COMPRESSION);
                translator.setExternalAttributes(0x81a40000);
                zip.add(translator);
                BytesSource notice = new BytesSource(Path.of(args[2]), license, Deflater.DEFAULT_COMPRESSION);
                notice.setExternalAttributes(0);
                zip.add(notice);
            }
        }
    }
}
