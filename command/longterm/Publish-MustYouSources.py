"""Assemble the exact launcher, runtime and shell sources. Never walk a profile or a game."""
import argparse
import collections
import io
import json
import os
from pathlib import Path, PurePosixPath
import re
import subprocess
import tarfile
import tomllib
import zipfile

ROOT = Path(__file__).resolve().parents[2]
UI = ROOT.parent / "material-design/project/rustui-rust"
BOX = ROOT.parent / "Gamelauncher-engine-box64"
APP = Path("project/gamelaucher_must_you")
FLUTTER = Path("project/gamelaucher_flutter")
CORE = Path("resource/code/launcher-core-rust")
NATIVE = Path("resource/code/windows-compat/GameNative")
RUNTIME = Path("support/mustyou/rustui")
DESIGN = "gamelaucher/" + RUNTIME.as_posix() + "/"
BOX_DIR = "Gamelauncher-engine-box64/"
GAMENATIVE_UPSTREAM = "b7fc079be72fbbd678f029ba0b83b2ff06db9b50"
CRATES = ("ui-core", "ui-flutterdesign", "ui-material3", "ui-platform", "ui-render", "ui-macros")


def git(folder, *args):
    return subprocess.check_output(["git", "-C", str(folder), *args])


class Distribution:
    def __init__(self):
        self.files = {}

    def add(self, name, contents):
        key = PurePosixPath(name)
        if key.is_absolute() or ".." in key.parts or ":" in str(key):
            raise ValueError(f"Invalid source entry {key}")
        if key.suffix.lower() in {".apk", ".jks", ".keystore", ".p12", ".pfx", ".pem",
                                  ".key", ".exe", ".dll", ".so", ".aab", ".log"}:
            raise ValueError(f"Unexpected binary or private input {key}")
        if key.name.lower() in {"release.properties", "local.properties", "google-services.json"}:
            raise ValueError(f"Machine configuration {key}")
        if key.as_posix() in self.files:
            raise ValueError(f"Duplicate entry {key}")
        self.files[key.as_posix()] = contents

    def local(self, relative):
        path = ROOT / relative
        if not path.resolve(strict=True).is_relative_to(ROOT):
            raise ValueError(f"Outside workspace {relative}")
        self.add("gamelaucher/" + Path(relative).as_posix(), path.read_bytes())

    def local_tree(self, relative, suffixes):
        folder = ROOT / relative
        if not folder.is_dir():
            raise FileNotFoundError(folder)
        for item in sorted(folder.rglob("*")):
            if item.is_file() and item.suffix.lower() in suffixes:
                self.local(item.relative_to(ROOT))


def launcher(bundle):
    for filename in ("Cargo.toml", "Cargo.lock", "build.rs", "README.md", "rust-toolchain.toml",
                     "RustUI.toml", "ui.json", "native/runtime_graphics_pipeline_bridge.cpp",
                     "native/android/build.gradle", "native/android/settings.gradle",
                     "native/android/gradle.properties", "native/android/DirectApkBridge.java",
                     "native/android/TranslationBridge.java", "native/android/KrkrSessionActivity.java"):
        bundle.local(APP / filename)
    bundle.local_tree(APP / "src", {".rs"})
    bundle.local("test/longterm/MustYouModelAcceptance.rs")
    bundle.local_tree(APP / "assets", {".json", ".txt"})
    for name in ("Cargo.toml", "Cargo.lock", "THIRD_PARTY_NOTICES.md"):
        bundle.local(CORE / name)
    bundle.local_tree(CORE / "src", {".rs", ".md", ".der"})
    bundle.local("LICENSE")
    bundle.local("resource/code/krkr/KrKr2-Next/LICENSE")
    bundle.local("resource/catalogs/duolan-resource-sources.json")
    for filename in ("windows/runner/runtime_graphics_pipeline.cpp",
                     "windows/runner/runtime_graphics_pipeline.h", "assets/icons/app_icon.png",
                     "android/app/src/main/java/org/github/gamelauncher/app/ScreenTranslationLocalOcr.java"):
        bundle.local(FLUTTER / filename)
    for manifest in (ROOT / APP / "assets/engines/windows").glob("*.json"):
        bundle.local(FLUTTER / "assets/engines/windows" / manifest.name)
    # Only this redistributable Ume Gothic typeface is a runtime dependency.
    # No test application or game data belongs to the source distribution.
    bundle.local(FLUTTER / "assets/test_games/kag3_demo/system_polyfill/font.ttf")
    bundle.local("command/Initialize-ProjectSdkEnvironment.ps1")
    bundle.local("command/DirectApkSigning.ps1")
    for filename in ("Build-GameLauncherMustYou.ps1", "Build-MustYouAndroid.ps1",
                     "Build-MustYouWineShell.ps1", "Export-MustYouAndroidGame.ps1",
                     "Stage-MustYouAndroidAssets.ps1", "Stage-MustYouRuntimeNotices.ps1",
                     "Compare-MustYouPackedApk.py",
                     "Resolve-Box64GameEnvironment.ps1", "Publish-MustYouSources.py"):
        bundle.local(Path("command/longterm") / filename)


def runtime_manifest(text):
    # Keep the compiled feature graph, excluding the independent CLI, showcase,
    # release tooling, examples and unlinked workspace packages.
    text = (text[:text.index("[[bin]]")] + "[build-dependencies]\nserde_json.workspace = true\n\n"
            + text[text.index("[features]"):])
    text = text[:text.index("[dev-dependencies]")]
    text = text[:text.index("[patch.crates-io]")] + text[text.index("[package]"):]
    text = re.sub(r'(?m)^(?:default-run|must-you-app-pack|exclude) = .+\n', "", text)
    text = text.replace('app-pack = ["dep:must-you-app-pack"]', 'app-pack = []')
    members = json.dumps(["crates/" + name for name in CRATES])
    return re.sub(r'(?m)^members = .+$', "members = " + members, text).rstrip() + "\n"


def runtime_files(target):
    sources = {Path("LICENSE"), Path("build.rs"), Path("src/cli/templates/windows_link.rs")}
    sources.update({
        # Release builds unpack the embedded ICU dictionaries and fonts.
        Path("crates/ui-render/src/packed_text.rs"),
        Path("crates/ui-platform/src/webview/android.rs"),
        Path("crates/ui-render/src/native_skia.rs"),
        Path("crates/ui-render/src/native_skia/state_layer.rs"),
    })
    for name in CRATES:
        base = Path("crates") / name
        if (UI / base / "build.rs").is_file():
            sources.add(base / "build.rs")
        for notice in (UI / base / "assets").rglob("*.txt"):
            if "LICENSE" in notice.name or "NOTICE" in notice.name:
                sources.add(notice.relative_to(UI))
    for folder in ("debug", "x86_64-linux-android/debug"):
        deps = target / folder / "deps"
        for name in (*CRATES, "rustui"):
            if name == "ui-macros" and folder != "debug":
                # Cargo always builds procedural macros for the host.
                continue
            candidates = deps.glob(name.replace("-", "_") + "-*.d")
            newest = max(candidates, key=lambda file: file.stat().st_mtime_ns)
            line = newest.read_text(encoding="utf-8").splitlines()[0]
            for entry in line.split(": ", 1)[1].split():
                path = Path(entry).resolve(strict=True)
                if path.is_relative_to(UI):
                    sources.add(path.relative_to(UI))
                elif not path.is_relative_to(target):
                    raise ValueError(f"Unexpected compiler input for {name}: {path.name}")
    android = Path("project/hosts/android/app/src/main")
    for file in ("AndroidManifest.xml", "java/org/rustui/gallery/RustUiActivity.java",
                 "java/org/rustui/gallery/RustUiFileProvider.java",
                 "java/org/github/krkr2/flutter_engine_bridge/FlutterEngineBridgePlugin.java"):
        sources.add(android / file)
    return sources

def pin_runtime(target):
    bundle = Distribution()
    manifest = runtime_manifest((UI / "Cargo.toml").read_text(encoding="utf-8"))
    tomllib.loads(manifest)
    bundle.add(DESIGN + "Cargo.toml", manifest.encode())
    for name in CRATES:
        path = Path("crates") / name / "Cargo.toml"
        text = (UI / path).read_text(encoding="utf-8")
        if name == "ui-flutterdesign":
            text = text.replace('file-manager = ["dep:ui-file-manager"]', 'file-manager = []')
            text = re.sub(r"(?m)^ui-file-manager = .+\n", "", text)
        tomllib.loads(text)
        bundle.add(DESIGN + path.as_posix(), text.encode())
    for path in sorted(runtime_files(target)):
        if not (UI / path).resolve(strict=True).is_relative_to(UI):
            raise ValueError(f"External UI source {path}")
        bundle.add(DESIGN + path.as_posix(), (UI / path).read_bytes())
    check_inputs(bundle)
    destination = ROOT / RUNTIME
    destination.mkdir(exist_ok=False, parents=True)
    for name, data in bundle.files.items():
        path = destination / name.removeprefix(DESIGN)
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
    print(f"Pinned {len(bundle.files)} RustUI build inputs in {destination}")


def rustui(bundle):
    bundle.local(RUNTIME / "LICENSE")
    bundle.local_tree(RUNTIME, {".toml", ".rs", ".otf", ".ttf", ".sksl", ".txt", ".java", ".xml"})


def box64(bundle, authority):
    info = json.loads(authority.read_text(encoding="utf-8-sig"))
    revision = info["sourceProjectRevision"]
    if info["result"] != "pass" or not re.fullmatch("[a-f0-9]{40}", revision):
        raise ValueError("Box64 has no verified source revision")
    paths = ["LICENSE", "command/longterm/Build-Box64GlibcArm64.ps1",
             "command/longterm/box64_authority.py", "command/longterm/zigcc.cmd",
             "support/source.json", info["sourcePatch"],
             "source/CMakeLists.txt", "source/LICENSE", "source/cmake", "source/external",
             "source/src", "source/libbox64/include", "source/libbox64/src",
             "source/cmake_uninstall.cmake.in", "source/gdbjit/reader.c",
             "source/configurator", "source/docs/gen/usage.json", "source/docs/gen/usage_cn.json",
             "source/tools/gen_dynacache_hashes.py",
             "source/rebuild_wrappers.py", "source/rebuild_wrappers_32.py",
             "source/rebuild_vulkan.py", "source/runTest.cmake", "source/system"]
    raw = git(BOX, "archive", "--format=tar", revision, "--", *paths)
    with tarfile.open(fileobj=io.BytesIO(raw), mode="r:") as archive:
        for item in archive:
            if item.isdir():
                continue
            if not item.isfile():
                raise ValueError(f"Unexpected Box64 entry {item.name}")
            data = archive.extractfile(item).read()
            if item.name == "source/CMakeLists.txt":
                # The ARM build normally stages an unrelated x64 bash executable
                # for a separate install target. No bash binary goes in this archive.
                bundle.add(BOX_DIR + "support/CMakeLists.build.txt", data)
                lines = data.splitlines(keepends=True)
                copies = [line for line in lines if b"/tests/box64-bash " in line]
                if len(copies) != 3 or not all(line.lstrip().startswith(
                        (b"configure_file(", b"install(PROGRAMS ")) for line in copies):
                    raise ValueError("Check the Box64 auxiliary executable rules")
                data = b"".join(line for line in lines if line not in copies)
            bundle.add(BOX_DIR + item.name, data)
    source = json.loads(bundle.files[BOX_DIR + "support/source.json"])
    if source["upstreamRevision"] != info["sourceRevision"]:
        raise ValueError("Box64 revision does not match its build record")
    return revision, info["sourceRevision"]


def gamenative(bundle):
    for name in ("LICENSE", "THIRD_PARTY_NOTICES", "build.gradle.kts", "settings.gradle.kts",
                 "gradle.properties", "gradle/libs.versions.toml",
                 "gradlew", "gradlew.bat", "gradle/wrapper/gradle-wrapper.properties",
                 "ubuntufs/build.gradle.kts", "ubuntufs/src/main/AndroidManifest.xml",
                 "ubuntufs/src/main/res/values/strings.xml", "app/build.gradle.kts",
                 "app/proguard-rules.pro", "app/src/main/AndroidManifest.xml",
                 "runtime-host-build/build.gradle.kts", "runtime-host-build/settings.gradle.kts",
                 "runtime-host-build/gradle.properties",
                 "runtime-host-build/gamenative-runtime-host/build.gradle.kts",
                 "runtime-host-build/gamenative-runtime-host/consumer-rules.pro"):
        bundle.local(NATIVE / name)
    for name in ("Build-DirectGameApk.ps1", "DirectGameGlibcBox64.ps1", "DirectGameIcons.ps1",
                 "DirectGameNativeApk.java", "DirectGameNativeApk.ps1", "DirectGamePayload.ps1",
                 "direct_apk_payload.py", "direct_apk_verifier.py", "direct_apk_zip_names.py",
                 "Prepare-OfflineDirectRuntime.ps1", "offline-direct-runtime-lock.json"):
        bundle.local(NATIVE / "tools" / name)
    for name in ("app/src/main/java", "app/src/nonXr/java",
                 "runtime-host-build/gamenative-runtime-host/src/main"):
        bundle.local_tree(NATIVE / name, {".kt", ".java", ".xml"})
    bundle.local_tree(NATIVE / "app/src/main/cpp", {
        ".h", ".hpp", ".c", ".cc", ".cpp", ".txt", ".md", ".frag", ".build",
        ".py", ".vert", ".in", ".sh", ".s", ".bp", ".list", ".cmake", ""})
    bundle.local_tree(NATIVE / "app/src/main/res", {".xml", ".webp", ".png", ".ttf"})
    bundle.local_tree(NATIVE / "app/src/main/assets", {
        ".glsl", ".pass1", ".rcp", ".box64rc", ".json", ".ini", ".md", ".icp", ".manifest"})
    bundle.local_tree(NATIVE / "app/src/modern/assets", {".json"})


def check_inputs(bundle):
    # Report file names only. Credential contents are never printed.
    secret = re.compile(rb"-----BEGIN (?:[A-Z0-9 ]* )?PRIVATE KEY-----|"
                        rb"gh[pousr]_[a-zA-Z0-9]{32,}|github_pat_[a-zA-Z0-9_]{40,}|"
                        rb"AKIA[0-9A-Z]{16}|sk-[a-zA-Z0-9_-]{32,}|"
                        rb"AIza[0-9A-Za-z_-]{35}|xox[baprs]-[a-zA-Z0-9-]{20,}")
    suspect = [key for key, data in bundle.files.items() if secret.search(data)]
    if suspect:
        raise ValueError("Review before publishing: " + ", ".join(suspect))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--target", type=Path, default=Path("H:/vibecoding/gamelaucher_must_youtarget"))
    parser.add_argument("--authority", type=Path, default=Path(
        "H:/vibecoding/gamelauchertarget/gamenative-box64-glibc/box64-pie-authority.json"))
    parser.add_argument("--audit", action="store_true")
    parser.add_argument("--pin-ui", action="store_true",
                        help="Freeze only the RustUI modules used by these two client targets")
    parser.add_argument("--stage", type=Path,
                        help="New build input directory for both managed release jobs")
    args = parser.parse_args()
    if args.pin_ui:
        pin_runtime(args.target)
        return
    bundle = Distribution()
    launcher(bundle)
    rustui(bundle)
    box_project, upstream = box64(bundle, args.authority)
    gamenative(bundle)
    version = tomllib.loads((ROOT / APP / "Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
    note = f"""# Must You {version} 对应源码

将两个目录保留在同一级。启动器入口位于 gamelaucher/project/gamelaucher_must_you。
Windows 需要 Rust MSVC、Windows SDK 和 C++ 工具链。首次获取依赖后可使用锁文件离线构建。
Android 另需 JDK 21、Gradle 8.14、Android SDK 36 与 NDK 27.3.13750724。
构建参数见项目 README 和 command/longterm 内的两个构建入口。签名使用自己的密钥。
不含签名配置、个人资料、游戏和运行缓存。

## 依赖范围

* gamelaucher/support/mustyou/rustui 只收录启动器所需的 RustUI 模块、字体、着色器、许可及 NativeActivity 源码。
  Cargo 清单去除了本版不使用的示例、命令行和独立工具。运行时代码沿用构建时源码。
* Gamelauncher-engine-box64 的项目提交为 {box_project}。
  上游 https://github.com/ptitSeb/box64/tree/{upstream} ，本版补丁见 support/patches。
  源码已经打过补丁。构建脚本会通过 Git 检查工作树和补丁，解压后应在该目录独立初始化 Git 并提交原始文件。
  构建原文见 support/CMakeLists.build.txt。源码包入口只省略额外复制和安装 x64 版 Bash 的三行，
  保留生成 ARM64 转译器、配置工具和动态缓存所需的源文件，不附带无关测试程序。
* GameNative 以 https://github.com/utkarshdalal/GameNative/tree/{GAMENATIVE_UPSTREAM} 为基础。
  重建空壳时先检出该提交及其大文件，再用本包 resource/code/windows-compat/GameNative 中的文件覆盖。
  原有 Gradle Wrapper JAR 和第三方预编译库取自上游。离线运行组件使用 tools/offline-direct-runtime-lock.json 指定的版本。
* 可直接从本版 Windows 发行包取出两个未写入游戏的 packaging-shell 模板供两端使用。
  Android 引擎库取自对应 ABI 的正式运行包。KRKR 1.2.0 的库及对应源码见
  https://github.com/nekobyran/Gamelauncher-engine-krkr/releases/tag/v1.2.0 。
* Ume Gothic O5 是字体依赖。保留 assets 下原有的文件路径使资源清单可直接使用。

组合应用按 AGPL-3.0-only 分发，许可原文和依赖说明位于 gamelaucher/LICENSE、
resource/code/launcher-core-rust/THIRD_PARTY_NOTICES.md 和应用 assets/APK-NOTICES.txt。
独立组件保留各自的许可及原作者声明。
"""
    bundle.add("README.md", note.encode("utf-8"))
    check_inputs(bundle)
    counts = collections.Counter(name.split("/")[0] for name in bundle.files)
    print(json.dumps({"files":counts, "bytes":sum(map(len, bundle.files.values())),
                      "box64":box_project, "version":version}))
    if args.audit:
        return
    release = Path(os.environ["CODEXMAX_RELEASE_DIR"])
    path = release / f"MustYou-{version}-corresponding-source.zip"
    with zipfile.ZipFile(path, "x", zipfile.ZIP_DEFLATED, compresslevel=6) as output:
        for name, data in sorted(bundle.files.items()):
            output.writestr(name, data)
    print(path)
    if args.stage:
        # Rebuild the launcher from the same members that will be distributed,
        # without copying any private checkout, Git history or signing files.
        args.stage.mkdir(parents=True, exist_ok=False)
        with zipfile.ZipFile(path) as package:
            for item in package.infolist():
                if item.filename.startswith(BOX_DIR):
                    continue
                if item.filename.startswith("gamelaucher/" + NATIVE.as_posix() + "/") and (
                    PurePosixPath(item.filename).name not in {"LICENSE", "THIRD_PARTY_NOTICES"}
                ):
                    continue
                package.extract(item, args.stage)
        print(f"Application build inputs at {args.stage}")


if __name__ == "__main__":
    main()
