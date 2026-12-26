//! 统一的 ffmpeg 子进程调用（原先 `direct.rs` / `asr_rec.rs` / `frame_recog.rs` /
//! `duanju_parse.rs` 各写了一份几乎相同的实现，此处合并为唯一入口）。
//!
//! 需要进度回调的场合继续用 `sj_media::run_ffmpeg`；这里只做「跑完看退出码」的简单封装。

use anyhow::{bail, Context, Result};
use std::path::Path;
use std::process::Stdio;

/// 跑一次 ffmpeg/ffprobe。`what` 用于报错文案（例如「提取音频」「合并分段」）。
pub async fn run_ff(ff: &Path, cwd: Option<&Path>, args: &[String], what: &str) -> Result<()> {
    let mut cmd = tokio::process::Command::new(ff);
    if let Some(d) = cwd {
        cmd.current_dir(d);
    }
    cmd.args(args).stdin(Stdio::null());
    let out = cmd.output().await.with_context(|| format!("启动 ffmpeg 失败（{what}）"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let tail: Vec<&str> = err.lines().rev().take(8).collect::<Vec<_>>().into_iter().rev().collect();
        bail!("{what} 失败：{}", tail.join("\n"));
    }
    Ok(())
}
