#requires -Version 7.0
# The Must You NativeActivity host plus the AndroidKeyStore / apksig extension.
# Run through codexmax build. Release builds use CODEXMAX_RELEASE_DIR.
[CmdletBinding()]
param(
    [ValidateSet('arm64-v8a','x86_64')][string]$Abi = 'arm64-v8a',
    [string]$TargetDirectory = 'H:/vibecoding/gamelaucher_must_youtarget',
    [string]$SigningProperties,
    [string]$ShellDirectory,
    [string]$EngineDirectory,
    [string]$SkiaArchive,
    [string]$Artifact,
    [string]$JavaHome = 'D:/vibecoding/sdk/gamelaucher-android-jdk21',
    [string]$GradleExecutable,
    [switch]$Release,
    [switch]$PackageOnly,
    [switch]$ReuseDebugHost
)
$ErrorActionPreference='Stop'
Set-StrictMode -Version Latest
if ($Release -and $ReuseDebugHost) { throw 'Release builds must compile the matching Android host.' }
$root=Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$RustUiRoot=(Resolve-Path -LiteralPath (Join-Path $root '../material-design/project/rustui-rust')).Path
if (!$SigningProperties) { $SigningProperties=Join-Path $root 'project/gamelaucher_flutter/android/release.properties' }
. "$root/command/Initialize-ProjectSdkEnvironment.ps1"
$env:JAVA_HOME=(Resolve-Path -LiteralPath $JavaHome).Path
$env:PATH="$env:JAVA_HOME/bin;$env:PATH"
$env:CARGO_TARGET_DIR=$TargetDirectory
$target=if ($Abi -eq 'x86_64') {'x86_64-linux-android'} else {'aarch64-linux-android'}
$env:ANDROID_NDK="$env:ANDROID_SDK_ROOT/ndk/27.3.13750724"
$bin="$env:ANDROID_NDK/toolchains/llvm/prebuilt/windows-x86_64/bin"
$arch=$target.Replace('-','_')
[Environment]::SetEnvironmentVariable("CARGO_TARGET_$($arch.ToUpperInvariant())_LINKER","$bin/${target}24-clang.cmd",'Process')
[Environment]::SetEnvironmentVariable("CC_$arch","$bin/${target}24-clang.cmd",'Process')
[Environment]::SetEnvironmentVariable("AR_$arch","$bin/llvm-ar.exe",'Process')
[Environment]::SetEnvironmentVariable("CXX_$arch","$bin/${target}24-clang++.cmd",'Process')
$profile=if ($Release) {'release'} else {'debug'}
$app="$root/project/gamelaucher_must_you"
$version=(Select-String -LiteralPath "$app/Cargo.toml" -Pattern '^version = "([^"]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
$versionParts=[version]$version
$code=10000*$versionParts.Major+100*$versionParts.Minor+$versionParts.Build
$work=Join-Path $TargetDirectory "android/mustyou-$Abi-$profile"
if ($SkiaArchive) { $work+='-skia' }
$null=New-Item -ItemType Directory -Force -Path $work
function Invoke-RequiredTool {
    param([string]$Tool,[string[]]$Parameters)
    & $Tool @Parameters
    if ($LASTEXITCODE -ne 0) { throw "$Tool returned $LASTEXITCODE" }
}
if (!$PackageOnly) {
    $cargoArgs=@('rustc','--offline','--lib','--crate-type','cdylib','--no-default-features','--target',$target,'--jobs','2')
    if ($SkiaArchive) {
        $env:SKIA_BINARIES_URL='file://'+(Resolve-Path -LiteralPath $SkiaArchive).Path.Replace('\','/')
        $cargoArgs+=@('--features','flutter-skia')
    }
    if ($Release) { $cargoArgs+=@('--locked','--release') }
    $cargoArgs+=@('--','-C','link-arg=-Wl,-z,max-page-size=16384,-z,common-page-size=16384')
    Push-Location -LiteralPath $app
    try { Invoke-RequiredTool "$env:CARGO_HOME/bin/cargo.exe" $cargoArgs }
    finally { Pop-Location }
}
if (!$Artifact) {
    if ($Release) {
        if (!$env:CODEXMAX_RELEASE_DIR) { throw 'Release packaging requires codexmax build --release' }
        $releasePath=$env:CODEXMAX_RELEASE_DIR -replace '^\\\\\?\\',''
        $Artifact=Join-Path $releasePath "MustYou-$version-android-$Abi.apk"
    } else { $Artifact=Join-Path $work 'MustYou-debug.apk' }
}
$hostRoot=Join-Path $RustUiRoot 'project/hosts/android/app/src/main'
$tools="$env:ANDROID_SDK_ROOT/build-tools/36.0.0"
$gradle=if ($GradleExecutable) {
    (Resolve-Path -LiteralPath $GradleExecutable).Path
} else {
    (Get-ChildItem -Path "$env:GRADLE_USER_HOME/wrapper/dists/gradle-8.14-all/*/gradle-8.14/bin/gradle.bat" -File |
        Select-Object -First 1).FullName
}
$stage=Join-Path $work ([guid]::NewGuid().ToString("N"))
$assets="$stage/assets"
$null=New-Item -ItemType Directory -Force -Path "$stage/java","$stage/res/drawable-nodpi",$assets
$ns='http://schemas.android.com/apk/res/android'
$package='org.gamelauncher.mustyou'
$doc=[xml](Get-Content -LiteralPath "$hostRoot/AndroidManifest.xml" -Raw -Encoding UTF8)
$manifest=$doc.manifest
$manifest.RemoveAttribute('package')
$manifest.application.SetAttribute('icon',$ns,'@drawable/launcher_icon') | Out-Null
$manifest.application.SetAttribute('theme',$ns,'@style/GameLauncherTheme') | Out-Null
$manifest.application.SetAttribute('allowBackup',$ns,'false') | Out-Null
Copy-Item -LiteralPath "$root/project/gamelaucher_flutter/assets/icons/app_icon.png" -Destination "$stage/res/drawable-nodpi/launcher_icon.png"
# Rust opens the KRKR C ABI by its absolute nativeLibraryDir path.
$manifest.application.SetAttribute('extractNativeLibs',$ns,'true') | Out-Null
$manifest.application.provider.SetAttribute('authorities',$ns,"$package.fileProvider")|Out-Null
foreach($permission in 'REQUEST_INSTALL_PACKAGES','POST_NOTIFICATIONS','READ_EXTERNAL_STORAGE','WRITE_EXTERNAL_STORAGE') {
    $entry=$doc.CreateElement('uses-permission')
    $entry.SetAttribute('name',$ns,"android.permission.$permission") | Out-Null
    if ($permission -in 'READ_EXTERNAL_STORAGE','WRITE_EXTERNAL_STORAGE') { $entry.SetAttribute('maxSdkVersion',$ns,'29') | Out-Null }
    $null=$manifest.InsertBefore($entry,$manifest.application)
}
$entry=$doc.CreateElement('intent')
$action=$doc.CreateElement('action')
$action.SetAttribute('name',$ns,'android.intent.action.VIEW')|Out-Null
$null=$entry.AppendChild($action)
$data=$doc.CreateElement('data')
$data.SetAttribute('mimeType',$ns,'application/vnd.android.package-archive')|Out-Null
$null=$entry.AppendChild($data)
$null=$manifest.queries.AppendChild($entry)
$runtime=$manifest.application.activity.CloneNode($true)
$runtime.SetAttribute('name',$ns,'org.gamelauncher.mustyou.KrkrSessionActivity')|Out-Null
$runtime.SetAttribute('exported',$ns,'false')|Out-Null
$runtime.SetAttribute('process',$ns,':krkr')|Out-Null
$null=$runtime.RemoveChild($runtime.SelectSingleNode('intent-filter'))
$null=$manifest.application.AppendChild($runtime)
$doc.Save("$stage/AndroidManifest.xml")
$java=@("$hostRoot/java/org/rustui/gallery/RustUiActivity.java","$hostRoot/java/org/rustui/gallery/RustUiFileProvider.java",
    "$hostRoot/java/org/github/krkr2/flutter_engine_bridge/FlutterEngineBridgePlugin.java",
    "$root/project/gamelaucher_flutter/android/app/src/main/java/org/github/gamelauncher/app/ScreenTranslationLocalOcr.java",
    "$app/native/android/DirectApkBridge.java","$app/native/android/TranslationBridge.java",
    "$app/native/android/KrkrSessionActivity.java")
Copy-Item -LiteralPath $java -Destination "$stage/java"
Invoke-RequiredTool "$bin/llvm-strip.exe" @('--strip-unneeded','-o',"$stage/librustui.so","$TargetDirectory/$target/$profile/libgamelaucher_must_you.so")
& "$PSScriptRoot/Stage-MustYouAndroidAssets.ps1" -FlutterRoot "$root/project/gamelaucher_flutter" -OutputDirectory $assets
Copy-Item -LiteralPath "$app/assets/APK-NOTICES.txt" -Destination $assets
Copy-Item -LiteralPath "$root/LICENSE" -Destination $assets
Copy-Item -LiteralPath "$root/resource/code/launcher-core-rust/THIRD_PARTY_NOTICES.md" -Destination "$assets/CORE-NOTICES.md"
& "$PSScriptRoot/Stage-MustYouRuntimeNotices.ps1" -OutputDirectory $assets
if ($ShellDirectory -and (Get-ChildItem -LiteralPath $ShellDirectory -File -Filter 'wine-android-shell-*.apk')) {
    $native=Join-Path $root 'resource/code/windows-compat/GameNative'
    Copy-Item -LiteralPath "$native/LICENSE" -Destination "$assets/GameNative-LICENSE.txt"
    Copy-Item -LiteralPath "$native/THIRD_PARTY_NOTICES" -Destination "$assets/GameNative-NOTICES.txt"
}
$unsigned="$stage/unsigned.apk"
$agp="$work/host-build"
$gradleArgs=@('--no-daemon','--max-workers=2','--console=plain','--project-dir',"$app/native/android",
    '--project-cache-dir',"$work/host-cache","-PhostStage=$stage","-PhostBuild=$agp",
    "-PhostCode=$code","-PhostVersion=$version","-PhostAbi=$Abi","-PdebugHost=$(!$Release)",
    'assembleRelease')
if (!$ReuseDebugHost) {
    Invoke-RequiredTool $gradle $gradleArgs
}
$baseApk=@(Get-ChildItem -LiteralPath "$agp/outputs/apk/release" -Filter '*-unsigned.apk' -File)
if ($baseApk.Count -ne 1) { throw 'Expected one unsigned Android host.' }
if ($ReuseDebugHost) {
    $hostInputs = @($java) + @(
        "$hostRoot/AndroidManifest.xml",
        "$app/native/android/build.gradle",
        "$app/native/android/res/values/styles.xml"
    )
    if (Get-Item -LiteralPath $hostInputs | Where-Object LastWriteTimeUtc -GT $baseApk[0].LastWriteTimeUtc) {
        throw 'Android host resources changed. Build without -ReuseDebugHost.'
    }
}
Copy-Item -LiteralPath $baseApk[0].FullName -Destination $unsigned
$zip=[IO.Compression.ZipFile]::Open($unsigned,[IO.Compression.ZipArchiveMode]::Update)
function Add-NativeAsset {
    param([string]$Path,[string]$ArchivePath,[IO.Compression.CompressionLevel]$Compression='NoCompression')
    $null=[IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip,$Path,$ArchivePath,$Compression)
}
try {
    Add-NativeAsset "$stage/librustui.so" "lib/$Abi/librustui.so"
    if ($EngineDirectory) {
        foreach ($entry in Get-ChildItem -LiteralPath $EngineDirectory -File -Filter '*.so') {
            if ($entry.Name -ne 'librustui.so') { Add-NativeAsset $entry.FullName "lib/$Abi/$($entry.Name)" }
        }
    }
    if ($ShellDirectory) {
        foreach ($entry in Get-ChildItem -LiteralPath $ShellDirectory -File -Filter '*-android-shell-*.apk') {
            Add-NativeAsset $entry.FullName "assets/packaging-shell/$($entry.Name)"
        }
    }
} finally { $zip.Dispose() }
$aligned="$stage/aligned.apk"
Invoke-RequiredTool "$tools/zipalign.exe" @('-P','16','4',$unsigned,$aligned)
if ($Release) {
    $sign=ConvertFrom-StringData (Get-Content -LiteralPath $SigningProperties -Raw)
    $env:RUSTUI_ANDROID_STORE_PASS=$sign.storePassword
    $env:RUSTUI_ANDROID_KEY_PASS=$sign.keyPassword
    $keystore=$sign.storeFile
    if (![IO.Path]::IsPathRooted($keystore)) { $keystore=Join-Path (Split-Path -Parent $SigningProperties) "app/$keystore" }
    $signArgs=@('--ks',$keystore,'--ks-key-alias',$sign.keyAlias,'--ks-pass','env:RUSTUI_ANDROID_STORE_PASS','--key-pass','env:RUSTUI_ANDROID_KEY_PASS')
} else {
    $key="$TargetDirectory/android/debug.keystore"
    $env:ANDROID_DEBUG_PASS='android'
    if (!(Test-Path -LiteralPath $key)) {
        Invoke-RequiredTool "$env:JAVA_HOME/bin/keytool.exe" @('-genkeypair','-keystore',$key,'-storepass:env','ANDROID_DEBUG_PASS','-keypass:env','ANDROID_DEBUG_PASS','-alias','androiddebugkey','-dname','CN=Android Debug,O=Android,C=US','-keyalg','RSA','-keysize','2048','-validity','10000')
    }
    $signArgs=@('--ks',$key,'--ks-key-alias','androiddebugkey','--ks-pass','env:ANDROID_DEBUG_PASS','--key-pass','env:ANDROID_DEBUG_PASS')
}
Invoke-RequiredTool "$tools/apksigner.bat" (@('sign','--min-sdk-version','24','--v4-signing-enabled','false')+$signArgs+@('--out',$Artifact,$aligned))
Invoke-RequiredTool "$tools/zipalign.exe" @('-c','-P','16','4',$Artifact)
Invoke-RequiredTool "$tools/apksigner.bat" @('verify','--min-sdk-version','24','--verbose',$Artifact)
[ordered]@{apk=$Artifact; bytes=(Get-Item -LiteralPath $Artifact).Length; abi=$Abi; version=$version} | ConvertTo-Json
