//! 原版 `ToolsDuanjuParseBatch`：批量把短剧视频跑多模态识别，得到「场景组」JSON
//! （`DuanjuSceneGroupModel`：`id / SceneName / Description / sta / end / Events`），
//! 同时写缓存库与视频旁边的 `<原名>_duanju_scene.json`。
//!
//! 原版依据：`XinRuiSuJianAI.Gongju/ToolsDuanjuParseBatch.cs`、`XinRuiSuJianAI/VideoDatabase.cs`
//! （`SaveDuanjuScene` / `SaveDuanjuSceneToSibling`）、`Api.Fcuntion_FenxiFile` 链路。

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

use crate::duanju::SceneGroup;

/// 原版：只有 `.mp4` 且大于 100MB 才先压缩
pub fn need_compress(video: &Path) -> bool {
    let ext = video.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let big = std::fs::metadata(video).map(|m| m.len() > 104_857_600).unwrap_or(false);
    ext == "mp4" && big
}

/// 原版 `CompressVideoAsync` 的参数（硬件编码优先，失败回退 `libx264 -preset veryfast -crf 30`）
/// ffmpeg8 用 `-fps_mode cfr` 替代原版 `-vsync cfr`。
pub fn compress_args(src: &Path, out: &Path, encoder: &str) -> Vec<String> {
    let hw = match encoder {
        "h264_nvenc" => Some(vec!["-c:v".to_string(), "h264_nvenc".into(), "-preset".into(), "p4".into(), "-rc".into(), "vbr".into(), "-cq".into(), "30".into()]),
        "h264_qsv" => Some(vec!["-c:v".to_string(), "h264_qsv".into(), "-preset".into(), "veryfast".into(), "-global_quality".into(), "30".into()]),
        _ => None,
    };
    let mut a: Vec<String> = vec!["-hide_banner".into(), "-loglevel".into(), "error".into(), "-y".into(), "-i".into(), src.to_string_lossy().to_string()];
    match hw {
        Some(h) => a.extend(h),
        None => a.extend(["-c:v", "libx264", "-preset", "veryfast", "-crf", "30"].map(|s| s.to_string())),
    }
    a.extend(
        [
            "-fps_mode",
            "cfr",
            "-vf",
            "scale='if(gt(iw,ih),-2,480)':'if(gt(iw,ih),480,-2)'",
            "-c:a",
            "aac",
            "-b:a",
            "96k",
            "-af",
            "aresample=async=1",
            "-movflags",
            "+faststart",
        ]
        .map(|s| s.to_string()),
    );
    a.push(out.to_string_lossy().to_string());
    a
}

fn fnv1a(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x1000_0000_01b3);
    }
    h
}

fn video_key(video: &Path) -> String {
    let meta = std::fs::metadata(video).ok();
    let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let mtime = meta
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("{}|{size}|{mtime}", video.to_string_lossy().to_lowercase())
}

/// 缓存库文件（等价原版 `VideoDatabase.GetFilePath(md5,"duanju_scene")`）
pub fn cache_path(video: &Path) -> PathBuf {
    sj_core::data_dir()
        .join("duanju_scene")
        .join(format!("{:016x}.json", fnv1a(&video_key(video))))
}

/// 视频旁的 `<原名>_duanju_scene.json`
pub fn sibling_path(video: &Path) -> PathBuf {
    let dir = video.parent().unwrap_or(Path::new("."));
    let stem = video.file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_else(|| "video".into());
    dir.join(format!("{stem}_duanju_scene.json"))
}

/// 原版导入时：缓存里有就不必再解析
pub fn read_cached(video: &Path) -> Option<String> {
    let p = cache_path(video);
    match std::fs::read_to_string(&p) {
        Ok(t) if !t.trim().is_empty() => Some(t),
        _ => None,
    }
}

pub fn is_parsed(video: &Path) -> bool {
    read_cached(video).is_some()
}

/// 原版 `SaveDuanjuScene` + `SaveDuanjuSceneToSibling`
pub fn save(video: &Path, json: &str) -> Result<(PathBuf, PathBuf)> {
    let c = cache_path(video);
    if let Some(d) = c.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(&c, json).with_context(|| format!("写入缓存失败：{}", c.display()))?;
    let s = sibling_path(video);
    std::fs::write(&s, json).with_context(|| format!("写入 {} 失败", s.display()))?;
    Ok((c, s))
}

/// 场景组序列化（字段名与原版 `DuanjuSceneGroupModel` 一致，缩进 2 空格）
pub fn groups_json(groups: &[SceneGroup]) -> Result<String> {
    Ok(serde_json::to_string_pretty(groups)?)
}

/// 单文件解析：>100MB 的 mp4 先压到短边 480 → 上传 → 提交识别 → 轮询 → 场景组 → 落盘
async fn run_ff(ffmpeg: &Path, args: &[String]) -> Result<()> {
    let out = tokio::process::Command::new(ffmpeg)
        .args(args)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .output()
        .await
        .with_context(|| format!("启动 {} 失败", ffmpeg.display()))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let tail: Vec<&str> = err.lines().rev().take(3).collect();
        anyhow::bail!("ffmpeg 退出码 {:?}：{}", out.status.code(), tail.into_iter().rev().collect::<Vec<_>>().join(" | "));
    }
    Ok(())
}

pub async fn run_file(
    ffmpeg: &Path,
    video: &Path,
    api_key: &str,
    model: &str,
    work: &Path,
) -> Result<(String, PathBuf, PathBuf)> {
    if api_key.trim().is_empty() {
        anyhow::bail!("请先配置 AI Key。");
    }
    let mut upload = video.to_path_buf();
    if need_compress(video) {
        std::fs::create_dir_all(work)?;
        let stem = video.file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_else(|| "video".into());
        let out = work.join(format!("{}_compressed.mp4", sj_core::safe_name(&stem)));
        let args = compress_args(video, &out, "");
        run_ff(ffmpeg, &args).await.context("压缩视频失败（已尝试硬件与软件编码）")?;
        upload = out;
    }
    let groups = crate::duanju::recognize_scene_groups(model, api_key, &upload, None).await?;
    if groups.is_empty() {
        anyhow::bail!("视频识别结果解析失败。");
    }
    let json = groups_json(&groups)?;
    let (c, s) = save(video, &json)?;
    Ok((json, c, s))
}

// ──────────────────────────── 测试 ────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::duanju::DuanjuEvent;

    #[test]
    fn compress_args_shape() {
        let a = compress_args(Path::new("C:/a.mp4"), Path::new("C:/b.mp4"), "");
        let s = a.join(" ");
        assert!(s.contains("-c:v libx264 -preset veryfast -crf 30"));
        assert!(s.contains("-fps_mode cfr"));
        assert!(s.contains("scale='if(gt(iw,ih),-2,480)':'if(gt(iw,ih),480,-2)'"));
        assert!(s.ends_with("C:/b.mp4"));
        let hw = compress_args(Path::new("C:/a.mp4"), Path::new("C:/b.mp4"), "h264_nvenc").join(" ");
        assert!(hw.contains("-c:v h264_nvenc -preset p4 -rc vbr -cq 30"));
        assert!(!hw.contains("libx264"));
    }

    #[test]
    fn groups_json_field_names() {
        let g = vec![SceneGroup {
            id: 1,
            scene_name: "客厅".into(),
            description: "两人争吵".into(),
            sta: 0.0,
            end: 12.5,
            events: vec![DuanjuEvent { sta: 1.0, end: 2.0, kind: String::new(), text: "台词".into() }],
        }];
        let j = groups_json(&g).unwrap();
        assert!(j.contains("\"SceneName\": \"客厅\""));
        assert!(j.contains("\"Events\""));
        assert!(j.contains("\"sta\": 12.5") || j.contains("\"end\": 12.5"));
    }

    #[test]
    fn sibling_name_rule() {
        let p = sibling_path(Path::new("C:/v/A_第一集.mp4"));
        assert!(p.to_string_lossy().ends_with("A_第一集_duanju_scene.json"));
    }
}
