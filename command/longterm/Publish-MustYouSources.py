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
DESIGN = "material-design/project/rustui-rust/"
NATIVE_DIR = "gamelaucher/" + NATIVE.as_posix() + "/"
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
        if key.is_absolute() or ".." in key.parts or ":" in str(key) or "\\" in str(key):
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
    app_manifest = tomllib.loads((ROOT / APP / "Cargo.toml").read_text(encoding="utf-8"))
    dependency = app_manifest["workspace"]["dependencies"]["rustui"]
    if dependency["path"] != "../../../" + DESIGN.rstrip("/"):
        raise ValueError("Launcher must reference the sibling material-design workspace")
    for section in (app_manifest, *app_manifest.get("target", {}).values()):
        rustui = section.get("dependencies", {}).get("rustui")
        if rustui and not rustui.get("workspace"):
            raise ValueError("All launcher targets must share one RustUI dependency")
    for filename in ("Cargo.toml", "Cargo.lock", "build.rs", "README.md", "rust-toolchain.toml",
                     "RustUI.toml", "ui.json", "native/runtime_graphics_pipeline_bridge.cpp",
                     "native/android/build.gradle", "native/android/settings.gradle",
                     "native/android/res/values/styles.xml",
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
                     "Compare-MustYouPackedApk.py", "Subset-MustYouMaterialIcons.py",
                     "Resolve-Box64GameEnvironment.ps1", "Publish-MustYouSources.py"):
        bundle.local(Path("command/longterm") / filename)


def runtime_manifest(text, name):
    # Only library targets are shipped. Preserve build dependencies and all
    # feature edges used by the application, including workspace inheritance.
    text = re.sub(r"(?ms)^\[\[(?:bin|example|test)\]\].*?(?=^\[|\Z)", "", text)
    if name == "rustui":
        text = text[:text.index("[dev-dependencies]")]
        text = text[:text.index("[patch.crates-io]")] + text[text.index("[package]"):]
        text = re.sub(r"(?m)^(?:default-run|must-you-app-pack|exclude) = .+\n", "", text)
        text = re.sub(r"(?m)^(app-pack(?:-runtime)?) = .+$", lambda match: match[1] + " = []", text)
        members = json.dumps(["crates/" + crate for crate in CRATES])
        text = re.sub(r"(?m)^members = \[[^]]*\]", "members = " + members, text)
    elif name == "ui-flutterdesign":
        text = text.replace('"dep:ui-file-manager", ', "")
        text = re.sub(r"(?m)^ui-file-manager = .+\n", "", text)
    tomllib.loads(text)
    return (text.rstrip() + "\n").encode()


def dep_paths(record):
    with record.open(encoding="utf-8") as stream:
        _, inputs = stream.readline().rstrip().split(": ", 1)
    # rustc escapes spaces but Windows path separators are literal.
    return {Path(part.replace("\\ ", " ")).resolve()
            for part in re.split(r"(?<!\\) +", inputs)}


def runtime_files(target):
    target = target.resolve(strict=True)
    sources = {Path("LICENSE"), Path("build.rs"), Path("src/cli/templates/windows_link.rs")}
    for folder, artifact in (("release", "gamelaucher_must_you.d"),
                             ("aarch64-linux-android/release", "libgamelaucher_must_you.d")):
        profile = target / folder
        linked = dep_paths(profile / artifact)
        if ROOT / APP / "src/lib.rs" not in linked or UI / "src/lib.rs" not in linked:
            raise ValueError(f"{folder} must be built from the launcher and shared RustUI workspace")
        if any("support/mustyou/rustui/" in path.as_posix().lower() for path in linked):
            raise ValueError(f"{folder} references the retired runtime copy")
        for name in (*CRATES, "rustui"):
            base = UI if name == "rustui" else UI / "crates" / name
            entry = base / "src/lib.rs"
            # Cargo builds procedural macros for the host even when cross-compiling.
            deps = (target / "release" if name == "ui-macros" else profile) / "deps"
            records = deps.glob(name.replace("-", "_") + "-*.d")
            for record in sorted(records, key=lambda p: p.stat().st_mtime_ns, reverse=True):
                inputs = dep_paths(record)
                if entry not in inputs or not inputs.issubset(linked):
                    continue
                for path in inputs:
                    if path.is_relative_to(profile / "build"):
                        # Generated data is reconstructed by the crate's build script.
                        continue
                    if path.is_relative_to(base / "src") and path.suffix == ".rs":
                        sources.add(path.relative_to(UI))
                    elif (path.is_relative_to(base / "assets") or path.is_relative_to(base / "src")) and path.suffix in {
                            ".otf", ".ttf", ".sksl", ".wgsl", ".png", ".json", ".txt"}:
                        sources.add(path.relative_to(UI))
                    else:
                        raise ValueError(f"Unexpected compiler input for {name}: {path.name}")
                break
            else:
                raise ValueError(f"No matching shared {name} dependency record for {folder}")
        # The final Cargo record also lists build-script inputs not read by rustc.
        for path in linked:
            if not path.is_relative_to(UI):
                continue
            relative = path.relative_to(UI)
            if relative in sources:
                continue
            if relative in {Path("crates/ui-render/assets") / f"Roboto-{weight}.ttf"
                            for weight in ("Regular", "Medium", "Bold")}:
                sources.add(relative)
            elif relative in {Path("crates") / name / "build.rs" for name in CRATES}:
                sources.add(relative)
            else:
                raise ValueError(f"Unmatched RustUI build input: {relative}")
    for name in ("ui-flutterdesign", "ui-material3", "ui-render"):
        for notice in (UI / "crates" / name / "assets").glob("*.txt"):
            if notice.name.endswith(("LICENSE.txt", "NOTICE.txt")):
                sources.add(notice.relative_to(UI))
    sources.add(Path("crates/ui-flutterdesign/assets/toast/MaterialIcons-NOTICE.txt"))
    android = Path("project/hosts/android/app/src/main")
    for file in ("AndroidManifest.xml", "java/org/rustui/gallery/RustUiActivity.java",
                 "java/org/rustui/gallery/RustUiFileProvider.java",
                 "java/org/github/krkr2/flutter_engine_bridge/FlutterEngineBridgePlugin.java"):
        sources.add(android / file)
    return sources


def rustui(bundle, target, compiled_archive=None, archived_files=()):
    for name in ("rustui", *CRATES):
        base = Path() if name == "rustui" else Path("crates") / name
        path = base / "Cargo.toml"
        text = (UI / path).read_text(encoding="utf-8")
        bundle.add(DESIGN + path.as_posix(), runtime_manifest(text, name))
    files = runtime_files(target)
    archived = {Path(item) for item in archived_files}
    if archived:
        if not compiled_archive or not archived <= files:
            raise ValueError("Archived inputs must be linked files from the pre-build source archive")
        with zipfile.ZipFile(compiled_archive) as archive:
            manifest = tomllib.loads(archive.read(f"gamelaucher/{APP.as_posix()}/Cargo.toml").decode())
            version = tomllib.loads((ROOT/APP/"Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
            if manifest["package"]["version"] != version:
                raise ValueError("Pre-build source archive version differs")
            for path in sorted(archived):
                name = DESIGN + path.as_posix()
                bundle.add(name, archive.read(name))
    for path in sorted(files - archived):
        if not (UI / path).resolve(strict=True).is_relative_to(UI):
            raise ValueError(f"External UI source {path}")
        bundle.add(DESIGN + path.as_posix(), (UI / path).read_bytes())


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


def previous_dependencies(bundle, archive):
    # Only the unchanged compatibility projects may cross the release boundary.
    # Never extract the old application, RustUI snapshot or launcher scripts.
    with zipfile.ZipFile(archive) as previous:
        manifest = tomllib.loads(previous.read(f"gamelaucher/{APP.as_posix()}/Cargo.toml").decode())
        if manifest["package"]["version"] != "1.3.27":
            raise ValueError("Expected the approved 1.3.27 corresponding-source archive")
        note = previous.read("README.md").decode()
        revision = re.search(r"Gamelauncher-engine-box64 的项目提交为 ([a-f0-9]{40})", note)
        if not revision or GAMENATIVE_UPSTREAM not in note:
            raise ValueError("Missing or unexpected compatibility source revisions")
        for item in previous.infolist():
            if item.is_dir() or not item.filename.startswith((BOX_DIR, NATIVE_DIR)):
                continue
            bundle.add(item.filename, previous.read(item))
    upstream = json.loads(bundle.files[BOX_DIR + "support/source.json"])["upstreamRevision"]
    if not re.fullmatch("[a-f0-9]{40}", upstream) or f"/box64/tree/{upstream}" not in note:
        raise ValueError("Box64 revision does not match the previous source record")
    for prefix in (NATIVE_DIR, BOX_DIR):
        if prefix + "LICENSE" not in bundle.files:
            raise ValueError(f"Missing license in {prefix}")
    return revision.group(1), upstream


def check_inputs(bundle):
    # Report file names only. Credential contents are never printed.
    secret = re.compile(rb"-----BEGIN (?:[A-Z0-9 ]* )?PRIVATE KEY-----|"
                        rb"gh[pousr]_[a-zA-Z0-9]{32,}|github_pat_[a-zA-Z0-9_]{40,}|"
                        rb"AKIA[0-9A-Z]{16}|sk-[a-zA-Z0-9_-]{32,}|"
                        rb"AIza[0-9A-Za-z_-]{35}|xox[baprs]-[a-zA-Z0-9-]{20,}")
    # Public is a Windows shared directory used by GameNative, not a personal profile.
    personal = re.compile(rb"(?i)\b[A-Z]:[\\/]+Users[\\/]+(?!Public[\\/])[^\\/ \r\n]+[\\/]")
    suspect = [key for key, data in bundle.files.items() if secret.search(data) or personal.search(data)]
    if suspect:
        raise ValueError("Review before publishing: " + ", ".join(suspect))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--target", type=Path, default=Path("H:/vibecoding/gamelaucher_must_youtarget"))
    parser.add_argument("--authority", type=Path, default=Path(
        "H:/vibecoding/gamelauchertarget/gamenative-box64-glibc/box64-pie-authority.json"))
    parser.add_argument("--audit", action="store_true")
    parser.add_argument("--compiled-archive", type=Path,
                        help="Same-version source ZIP preserved before compiling both targets")
    parser.add_argument("--archived-file", action="append", default=[],
                        help="Linked RustUI file changed after compilation, relative to rustui-rust")
    parser.add_argument("--previous-source", type=Path,
                        help="Reuse only Box64 and GameNative from the approved 1.3.27 source ZIP")
    args = parser.parse_args()
    bundle = Distribution()
    launcher(bundle)
    rustui(bundle, args.target, args.compiled_archive, args.archived_file)
    if args.previous_source:
        box_project, upstream = previous_dependencies(bundle, args.previous_source)
    else:
        box_project, upstream = box64(bundle, args.authority)
        gamenative(bundle)
    version = tomllib.loads((ROOT / APP / "Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
    note = f"""# Must You {version} 对应源码

解压后保持 gamelaucher、material-design 和 Gamelauncher-engine-box64 三个目录并列。
启动器入口位于 gamelaucher/project/gamelaucher_must_you，清单以相对路径引用共享框架。
在启动器目录执行 cargo metadata --locked --format-version 1 可以核对依赖路径。
常规构建从同一份工作区读取 rustui-rust 及六个子库，不需要也不使用旧的 support 目录。
Windows 需要 Rust MSVC、Windows SDK 和 C++ 工具链。首次获取依赖后可使用锁文件离线构建。
Android 另需 JDK 21、Gradle 8.14、Android SDK 36 与 NDK 27.3.13750724。
Android 构建入口可用 -JavaHome 和 -GradleExecutable 指定 JDK 根目录与 Gradle 执行文件。
其他参数见项目 README 和 command/longterm 内的两个构建入口。签名使用自己的密钥。
不含签名配置、个人资料、游戏和运行缓存。

## 依赖范围

* material-design/project/rustui-rust 只收录两端发布构建所需的 RustUI 模块、构建入口、字体、着色器、许可及 Android 宿主源码。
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


if __name__ == "__main__":
    main()
