//! 工具页「图片对口型」（原版 `ToolsImgDuiKouXing`）与「视频对口型」（原版 `ToolsVideoDuiKouXing`）。
//!
//! 图片：上传人物图 + 驱动音频 → `Fcuntion_ImgDuiKouXing`（`shuziren_standard` / `shuziren_max`，
//! `mode=audio|text`）→ 每 5s 轮询 `Fcuntion_GetImgDuiKouXing` 到 `data.video_url` → 下载成片。
//! 视频：上传人物视频 + 音频 → `Fcuntion_DuiKouXing`（模型号取 `GetAiModelList` 第一项）→ 同样轮询。
//! 成片落在程序目录 `AiVideoCache\`（原版同路径），并抽一帧做封面。

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LipSyncOpts {
    /// `img` | `video`
    pub kind: String,
    /// 图片对口型：`standard` | `max`（原版 `shuziren_standard` / `shuziren_max`）
    #[serde(default = "d_standard")]
    pub quality: String,
    /// 图片对口型驱动方式：`audio`（音频驱动，默认）| `text`（文本驱动）
    #[serde(default = "d_audio")]
    pub mode: String,
    #[serde(default)]
    pub prompt: String,
    /// 文本驱动时的配音文案
    #[serde(default)]
    pub content: String,
}
fn d_standard() -> String {
    "standard".into()
}
fn d_audio() -> String {
    "audio".into()
}

/// 原版 `modelCode = ModelMaxRadio ? "shuziren_max" : "shuziren_standard"` 与计费文案
pub fn img_model_code(quality: &str) -> &'static str {
    if quality == "max" {
        "shuziren_max"
    } else {
        "shuziren_standard"
    }
}

pub fn img_model_name(quality: &str) -> &'static str {
    if quality == "max" {
        "高清版"
    } else {
        "标准版"
    }
}

pub fn img_price(quality: &str) -> f64 {
    if quality == "max" {
        0.08
    } else {
        0.06
    }
}

/// 原版确认框文案：`即将使用【高清版】生成数字人口播视频 / 驱动方式：文本驱动 / 计费：0.08 元/秒（按音频时长结算）`
pub fn confirm_text(opts: &LipSyncOpts) -> String {
    format!(
        "即将使用【{}】生成数字人口播视频\n驱动方式：{}\n计费：{} 元/秒（按音频时长结算）\n\n确认开始生成吗？",
        img_model_name(&opts.quality),
        if opts.mode == "text" { "文本驱动" } else { "音频驱动" },
        fmt_price(img_price(&opts.quality))
    )
}

fn fmt_price(p: f64) -> String {
    let s = format!("{p:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// 原版 `AiVideoCache\shuziren_<guid>.mp4` / `duikouxing_<guid>.mp4`
pub fn cache_dir(exe_dir: &Path) -> PathBuf {
    exe_dir.join("AiVideoCache")
}

pub fn cache_name(kind: &str, stamp: u64) -> String {
    let prefix = if kind == "video" { "duikouxing" } else { "shuziren" };
    format!("{prefix}_{stamp:016x}.mp4")
}

/// 成片状态文案：原版 `时长 X 秒` + `· 消耗 N 金币`（没有就只写「生成完成」）
pub fn status_text(duration_seconds: f64, cost_jinbi: f64) -> String {
    let mut s = if duration_seconds > 0.0 { format!("时长 {} 秒", trim1(duration_seconds)) } else { "生成完成".to_string() };
    if cost_jinbi > 0.0 {
        s.push_str(&format!(" · 消耗 {} 金币", trim1(cost_jinbi)));
    }
    s
}

fn trim1(v: f64) -> String {
    let s = format!("{v:.1}");
    s.trim_end_matches(".0").to_string()
}

/// 原版 `PollTask`：每 5s 一次，返回成片地址
async fn poll<F, Fut>(mut query: F) -> Result<String>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<Option<String>>>,
{
    for _ in 0..720 {
        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        if let Some(url) = query().await? {
            return Ok(url);
        }
    }
    bail!("生成超时（超过 1 小时）")
}

pub struct LipSyncIn<'a> {
    pub key: &'a str,
    /// 人物图（img）或人物视频（video）的本地路径
    pub person: &'a Path,
    /// 驱动音频（音频驱动/视频对口型必填）
    pub audio: Option<&'a Path>,
}

/// 跑一次对口型：上传 → 提交 → 轮询 → 下载成片，返回（本地成片路径，远端地址）
pub async fn run_lip_sync(inp: &LipSyncIn<'_>, opts: &LipSyncOpts, exe_dir: &Path, model_hint: &str) -> Result<(PathBuf, String)> {
    if inp.key.trim().is_empty() {
        bail!("请先配置 AI Key。");
    }
    match opts.kind.as_str() {
        "video" => {
            let audio = inp.audio.ok_or_else(|| anyhow::anyhow!("请先上传音频文件。"))?;
            if !inp.person.is_file() {
                bail!("请先上传人物口播视频。");
            }
            let mime_a = audio_mime(audio);
            let audio_url = sj_ai::jike_upload_file(audio, inp.key, mime_a).await?;
            let video_url = sj_ai::jike_upload_file(inp.person, inp.key, "video/mp4").await?;
            let model = if model_hint.trim().is_empty() {
                sj_ai::ai_model_list("duikouxing")
                    .await
                    .ok()
                    .and_then(|v| v.first().cloned())
                    .unwrap_or_default()
            } else {
                model_hint.trim().to_string()
            };
            if model.is_empty() {
                bail!("该 Key 下没有可用的对口型模型");
            }
            let task = sj_ai::submit_duikou(&model, inp.key, &audio_url, &video_url).await?;
            let url = poll(|| sj_ai::query_duikou(&task)).await?;
            let local = cache_dir(exe_dir).join(cache_name("video", stamp()));
            sj_ai::download_file(&url, &local).await?;
            Ok((local, url))
        }
        _ => {
            if !inp.person.is_file() {
                bail!("请先导入核心人物图片。");
            }
            if opts.mode == "text" {
                if opts.content.trim().is_empty() {
                    bail!("文本驱动模式请先输入配音文案内容。");
                }
            } else if inp.audio.is_none() {
                bail!("请先上传驱动音频/参考音色。");
            }
            let audio_url = match inp.audio {
                Some(a) => sj_ai::jike_upload_file(a, inp.key, audio_mime(a)).await?,
                None => String::new(),
            };
            let img_url = sj_ai::jike_upload_file(inp.person, inp.key, image_mime(inp.person)).await?;
            let model = img_model_code(&opts.quality);
            let task = sj_ai::submit_img_duikou(
                model,
                inp.key,
                &audio_url,
                &img_url,
                &opts.prompt,
                &opts.mode,
                &opts.content,
            )
            .await?;
            let url = poll(|| sj_ai::query_img_duikou(&task)).await?;
            let local = cache_dir(exe_dir).join(cache_name("img", stamp()));
            sj_ai::download_file(&url, &local).await?;
            Ok((local, url))
        }
    }
}

/// 抽成片首帧当封面（原版 `ExtractVideoCoverAsync`）
pub async fn extract_cover(ffmpeg: &Path, video: &Path) -> Option<PathBuf> {
    let out = video.with_extension("jpg");
    let args: Vec<String> = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-y".into(),
        "-ss".into(),
        "0".into(),
        "-i".into(),
        video.to_string_lossy().to_string(),
        "-frames:v".into(),
        "1".into(),
        "-q:v".into(),
        "3".into(),
        out.to_string_lossy().to_string(),
    ];
    let ok = tokio::process::Command::new(ffmpeg)
        .args(&args)
        .stdin(std::process::Stdio::null())
        .output()
        .await
        .map(|o| o.status.success())
        .unwrap_or(false);
    if ok && out.is_file() {
        Some(out)
    } else {
        None
    }
}

fn stamp() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0)
}

fn audio_mime(p: &Path) -> &'static str {
    match p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default().as_str() {
        "wav" => "audio/wav",
        "m4a" => "audio/mp4",
        "aac" => "audio/aac",
        "flac" => "audio/flac",
        _ => "audio/mpeg",
    }
}

fn image_mime(p: &Path) -> &'static str {
    match p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default().as_str() {
        "png" => "image/png",
        "bmp" => "image/bmp",
        "webp" => "image/webp",
        _ => "image/jpeg",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_codes_and_prices() {
        assert_eq!(img_model_code("max"), "shuziren_max");
        assert_eq!(img_model_code("standard"), "shuziren_standard");
        assert_eq!(img_model_name("max"), "高清版");
        assert!((img_price("max") - 0.08).abs() < 1e-9);
        assert!((img_price("standard") - 0.06).abs() < 1e-9);
    }

    #[test]
    fn confirm_matches_original() {
        let o = LipSyncOpts {
            kind: "img".into(),
            quality: "max".into(),
            mode: "text".into(),
            prompt: String::new(),
            content: "你好".into(),
        };
        let t = confirm_text(&o);
        assert!(t.contains("【高清版】"));
        assert!(t.contains("驱动方式：文本驱动"));
        assert!(t.contains("计费：0.08 元/秒"));
    }

    #[test]
    fn cache_names() {
        assert!(cache_name("img", 1).starts_with("shuziren_"));
        assert!(cache_name("video", 1).starts_with("duikouxing_"));
        assert_eq!(cache_dir(Path::new("C:/app")), PathBuf::from("C:/app/AiVideoCache"));
    }

    #[test]
    fn status_formatting() {
        assert_eq!(status_text(0.0, 0.0), "生成完成");
        assert_eq!(status_text(12.34, 0.0), "时长 12.3 秒");
        assert_eq!(status_text(12.0, 30.0), "时长 12 秒 · 消耗 30 金币");
    }
}
