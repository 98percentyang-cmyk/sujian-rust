//! 本机 CosyVoice2 配音服务（:6010）的探测与自动拉起。
//!
//! 对齐原版 `PythonServiceHelper.EnsureServiceRunning` / `PreloadCosyVoiceAsync`：
//! 先探 `/health`（2 秒超时），通了就直接用；不通就按
//! `<root>\BaseData\CosyVoice\python_cosyvoice\python.exe <root>\BaseData\CosyVoice\cosyvoice2\service.py`
//! 起（带 `COSYVOICE_FP16=1`、无窗口），每 500ms 轮询一次 `health`，最多等 `wait_secs` 秒。
//!
//! 原版在配音页一进页面就预热；我们改成「真正要合成前确保一次」，行为等价但不占显存。

use anyhow::{bail, Result};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// `health` 探测（原版 `_healthClient` 2 秒超时）
pub async fn health_ok(url: &str) -> bool {
    let Ok(c) = reqwest::Client::builder()
        .timeout(Duration::from_secs(2))
        .build()
    else {
        return false;
    };
    match c.get(url).send().await {
        Ok(r) => r.status().is_success(),
        Err(_) => false,
    }
}

/// 在一个根目录下找 CosyVoice2 的 python 与 service.py
fn locate(root: &Path) -> Option<(PathBuf, PathBuf)> {
    let cosy = root.join("BaseData").join("CosyVoice");
    let script = cosy.join("cosyvoice2").join("service.py");
    if !script.is_file() {
        return None;
    }
    let py = cosy.join("python_cosyvoice").join("python.exe");
    if py.is_file() {
        return Some((py, script));
    }
    // 退到便携 python（原版 `FindPythonExe` 的 python_light / python_heavy）
    for sub in ["python_light", "python_heavy"] {
        let p = root.join("BaseData").join(sub).join("python.exe");
        if p.is_file() {
            return Some((p, script));
        }
    }
    Some((PathBuf::from("python"), script))
}

/// 确保 `base`（如 `http://127.0.0.1:6010`）上的本机配音服务可用
///
/// `roots` 是查找 `BaseData` 的候选根目录（按优先级），返回一句可写进日志的状态说明。
pub async fn ensure_local_clone(base: &str, roots: &[PathBuf], wait_secs: u64) -> Result<String> {
    let base = base.trim().trim_end_matches('/');
    if base.is_empty() {
        bail!("本机配音服务地址未配置");
    }
    let health = format!("{base}/health");
    if health_ok(&health).await {
        return Ok(format!("本机配音服务已在线（{base}）"));
    }
    let found = roots.iter().find_map(|r| locate(r));
    let Some((python, script)) = found else {
        bail!("本机配音服务未启动，且没找到 BaseData\\CosyVoice\\cosyvoice2\\service.py（原版同路径）");
    };
    let cwd = script.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    #[cfg(windows)]
    let mut cmd = {
        use std::os::windows::process::CommandExt;
        let mut c = std::process::Command::new(&python);
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        c
    };
    #[cfg(not(windows))]
    let mut cmd = std::process::Command::new(&python);
    let spawned = cmd
        .arg(&script)
        .current_dir(&cwd)
        .env("COSYVOICE_FP16", "1")
        .spawn();
    match spawned {
        Ok(_) => {}
        Err(e) => bail!("启动本机配音服务失败（{}）：{e}", python.display()),
    }
    let loops = wait_secs.saturating_mul(2).max(2);
    for _ in 0..loops {
        tokio::time::sleep(Duration::from_millis(500)).await;
        if health_ok(&health).await {
            return Ok(format!("已自动拉起本机配音服务（{base}，约 {}s）", wait_secs / 2));
        }
    }
    bail!("本机配音服务启动超时（{wait_secs}s），请看 {cwd:?} 下的日志")
}
