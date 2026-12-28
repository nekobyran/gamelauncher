//! Use Android's SDK signer on desktop and AndroidKeyStore on device.
//! Signing credentials are inherited from the host, never stored in job JSON.
use super::Identity;
use anyhow::Result;
use std::path::Path;

#[cfg(target_os = "android")]
pub(super) fn sign(
    unsigned: &Path,
    signed: &Path,
    id: &Identity<'_>,
    launcher: &str,
) -> Result<()> {
    let data = serde_json::json!({"unsigned":unsigned,"signed":signed,
        "package":id.application_id,"title":id.title,"version":id.version,"code":id.code,
        "minSdk":id.min_sdk,"targetSdk":id.target_sdk,"launcher":launcher,"orientation":id.orientation});
    crate::android_host::package_operation("sign", &data).map_err(anyhow::Error::msg)?;
    Ok(())
}

#[cfg(not(target_os = "android"))]
fn invoke(cmd: &mut std::process::Command, description: &str) -> Result<String> {
    use anyhow::{Context, ensure};
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let output = cmd
        .output()
        .with_context(|| format!("未能启动 {description}"))?;
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    ensure!(
        output.status.success(),
        "{description} 失败 {} {}",
        text.trim(),
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(text)
}

#[cfg(not(target_os = "android"))]
pub(super) fn sign(
    unsigned: &Path,
    signed: &Path,
    id: &Identity<'_>,
    _launcher: &str,
) -> Result<()> {
    use anyhow::{Context, ensure};
    use std::{env, fs, path::PathBuf, process::Command};
    let sdk = env::var_os("ANDROID_HOME")
        .or_else(|| env::var_os("ANDROID_SDK_ROOT"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("D:/vibecoding/sdk/android"));
    let tools = fs::read_dir(sdk.join("build-tools"))
        .context("找不到 Android SDK build-tools")?
        .collect::<std::io::Result<Vec<_>>>()?
        .into_iter()
        .map(|e| e.path())
        .filter(|p| p.join("lib/apksigner.jar").is_file())
        .max_by_key(|p| {
            p.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .split('.')
                .map(|part| part.parse::<u32>().unwrap_or(0))
                .collect::<Vec<_>>()
        })
        .context("请安装包含 apksigner 的 Android 构建工具")?;
    let java_home = env::var_os("JAVA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("D:/vibecoding/sdk/gamelaucher-android-jdk21"));
    let java = java_home
        .join("bin")
        .join(if cfg!(windows) { "java.exe" } else { "java" });
    let jar = tools.join("lib/apksigner.jar");
    let aligned = unsigned.with_extension("aligned.apk");
    let zipalign = tools.join(if cfg!(windows) {
        "zipalign.exe"
    } else {
        "zipalign"
    });
    invoke(
        Command::new(&zipalign)
            .args(["-P", "16", "4"])
            .arg(unsigned)
            .arg(&aligned),
        "APK 对齐",
    )?;
    let mut command = Command::new(&java);
    command.arg("-jar").arg(&jar).arg("sign");
    if let Some(key) = env::var_os("RUSTUI_ANDROID_KEYSTORE") {
        let alias = env::var_os("RUSTUI_ANDROID_KEY_ALIAS").context("没有指定 APK 签名别名")?;
        command
            .arg("--ks")
            .arg(key)
            .arg("--ks-key-alias")
            .arg(alias)
            .args([
                "--ks-pass",
                "env:RUSTUI_ANDROID_STORE_PASS",
                "--key-pass",
                "env:RUSTUI_ANDROID_KEY_PASS",
            ]);
    } else {
        let home = env::var_os("ANDROID_USER_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                env::var_os("USERPROFILE")
                    .or_else(|| env::var_os("HOME"))
                    .map(|p| PathBuf::from(p).join(".android"))
            })
            .context("找不到 Android 用户目录")?;
        let key = home.join("debug.keystore");
        if !key.is_file() {
            fs::create_dir_all(&home)?;
            let keytool = java_home.join("bin").join(if cfg!(windows) {
                "keytool.exe"
            } else {
                "keytool"
            });
            invoke(
                Command::new(keytool)
                    .env("ANDROID_DEBUG_PASS", "android")
                    .args(["-genkeypair", "-keystore"])
                    .arg(&key)
                    .args([
                        "-storepass:env",
                        "ANDROID_DEBUG_PASS",
                        "-keypass:env",
                        "ANDROID_DEBUG_PASS",
                        "-alias",
                        "androiddebugkey",
                        "-dname",
                        "CN=Android Debug,O=Android,C=US",
                        "-keyalg",
                        "RSA",
                        "-keysize",
                        "2048",
                        "-validity",
                        "10000",
                    ]),
                "创建 Android 调试签名",
            )?;
        }
        command
            .env("ANDROID_DEBUG_PASS", "android")
            .arg("--ks")
            .arg(key)
            .args([
                "--ks-key-alias",
                "androiddebugkey",
                "--ks-pass",
                "env:ANDROID_DEBUG_PASS",
                "--key-pass",
                "env:ANDROID_DEBUG_PASS",
            ]);
    }
    invoke(
        command
            .args([
                "--min-sdk-version",
                "24",
                "--v1-signing-enabled",
                "false",
                "--v2-signing-enabled",
                "true",
                "--v3-signing-enabled",
                "true",
                "--v4-signing-enabled",
                "false",
                "--out",
            ])
            .arg(signed)
            .arg(&aligned),
        "APK 签名",
    )?;
    let result = invoke(
        Command::new(java)
            .arg("-jar")
            .arg(jar)
            .args(["verify", "--min-sdk-version", "24", "--verbose"])
            .arg(signed),
        "APK 验签",
    )?;
    for scheme in ["v2", "v3"] {
        ensure!(
            result
                .lines()
                .any(|l| l.contains(&format!("Verified using {scheme} scheme"))
                    && l.trim_end().ends_with("true")),
            "缺少有效的 {scheme} 签名"
        );
    }
    let aapt = tools.join(if cfg!(windows) { "aapt.exe" } else { "aapt" });
    let badging = invoke(
        Command::new(aapt).args(["dump", "badging"]).arg(signed),
        "读取已签名 APK 信息",
    )?;
    let identity = format!(
        "package: name='{}' versionCode='{}' versionName='{}'",
        id.application_id, id.code, id.version
    );
    ensure!(
        badging.lines().any(|s| s.starts_with(&identity))
            && badging.contains(&format!("sdkVersion:'{}'", id.min_sdk))
            && badging.contains(&format!("targetSdkVersion:'{}'", id.target_sdk)),
        "已签名 APK 的包名、版本或 SDK 信息不匹配"
    );
    Ok(())
}
