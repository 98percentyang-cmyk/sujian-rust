//! 字幕识别公共入口 + 逐视频字幕缓存 + srt.json / gaixie_video.json 读写。
//!
//! 对齐原版：
//!   * `SubtitleService.RecognizeAsync`：先查字幕缓存（原版 VideoDatabase），没有再走 火山ASR / 本机识别
//!   * `VolcanoAsrHelper`：抽出 mp3 → 上传中转站 → openspeech bigmodel submit/query → utterances 转时间段
//!   * `PiliangZhiChu.PrepareSrtJsonAsync`：`[{sta,end,text}]`（保留 1 位小数）写 `srt.json`
//!   * `PiliangZhiChu.RunAnalysisAsync`：整理后的片段写 `gaixie_video.json`（`[{id,type,content,sta,end,duration}]`）

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use sj_media::Segment;

// ---------------------------------------------------------------- 手动导入 SRT

/// 解析 SRT 时间轴 `00:00:01,000` / `00:00:01.000`
fn srt_ts(s: &str) -> Option<f64> {
    let s = s.trim().replace(',', ".");
    let mut it = s.split(':');
    let h: f64 = it.next()?.trim().parse().ok()?;
    let m: f64 = it.next()?.trim().parse().ok()?;
    let sec: f64 = it.next()?.trim().parse().ok()?;
    Some(h * 3600.0 + m * 60.0 + sec)
}

/// 解析 SRT 文本为分段（原版「手动导入SRT【免费】」：直接吃用户自己的字幕，不跑识别）
pub fn parse_srt(text: &str) -> Vec<Segment> {
    let mut out: Vec<Segment> = Vec::new();
    let body = text.trim_start_matches('\u{feff}').replace("\r\n", "\n").replace('\r', "\n");
    for blk in body.split("\n\n") {
        let lines: Vec<&str> = blk.lines().map(|x| x.trim()).filter(|x| !x.is_empty()).collect();
        if lines.is_empty() {
            continue;
        }
        let idx = lines.iter().position(|l| l.contains("-->"));
        let Some(i) = idx else { continue };
        let mut tp = lines[i].split("-->");
        let (Some(a), Some(b)) = (tp.next().and_then(srt_ts), tp.next().and_then(srt_ts)) else {
            continue;
        };
        let txt = lines[i + 1..].join(" ").trim().to_string();
        if b > a && !txt.is_empty() {
            out.push(Segment { start: a, end: b, text: txt });
        }
    }
    out
}

/// 导入用户 SRT 并写成该视频的字幕缓存，返回（段数, srt.json 路径）
pub fn import_srt(video: &Path, srt: &Path) -> Result<(usize, PathBuf)> {
    let text = std::fs::read_to_string(srt)
        .with_context(|| format!("读取 SRT 失败：{}", srt.display()))?;
    let segs = parse_srt(&text);
    if segs.is_empty() {
        bail!("这个 SRT 没解析出任何字幕段（确认是标准 SRT 格式）");
    }
    let cp = write_cache(video, &segs)
        .unwrap_or_else(|| video.with_extension("srt.json"));
    if !cp.is_file() {
        write_srt_json(&cp, &segs)?;
    }
    Ok((segs.len(), cp))
}

// ---------------------------------------------------------------- srt.json

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SrtJsonItem {
    pub sta: f64,
    pub end: f64,
    #[serde(default)]
    pub text: String,
}

/// 原版 `PrepareSrtJsonAsync`：`[{sta:Round(…,1), end:Round(…,1), text}]`
pub fn write_srt_json(path: &Path, segs: &[Segment]) -> Result<()> {
    write_items(path, segs, 1)
}

fn write_items(path: &Path, segs: &[Segment], decimals: i32) -> Result<()> {
    let scale = 10f64.powi(decimals);
    let items: Vec<SrtJsonItem> = segs
        .iter()
        .filter(|s| s.end > s.start && !s.text.trim().is_empty())
        .map(|s| SrtJsonItem {
            sta: (s.start * scale).round() / scale,
            end: (s.end * scale).round() / scale,
            text: s.text.trim().to_string(),
        })
        .collect();
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    std::fs::write(path, serde_json::to_string_pretty(&items)?)
        .with_context(|| format!("写 SRT JSON 失败：{}", path.display()))
}

/// 读取 srt.json（或用户导入的 SRT JSON）；兼容 `[{sta,end,text}]` 与带 `start/end` 的写法
pub fn read_srt_json(path: &Path) -> Option<Vec<Segment>> {
    let text = std::fs::read_to_string(path).ok()?;
    let v: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    let arr = v.as_array()?;
    let mut out = Vec::new();
    for it in arr {
        let sta = it.get("sta").and_then(|x| x.as_f64()).or_else(|| it.get("start").and_then(|x| x.as_f64()))?;
        let end = it.get("end").and_then(|x| x.as_f64())?;
        let text = it.get("text").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        if !text.is_empty() && end > sta {
            out.push(Segment { start: sta, end, text });
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

// ---------------------------------------------------------------- 字幕缓存（原版 VideoDatabase）

fn fnv1a(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// 缓存键 = 视频路径 + 文件大小 + 修改时间（换文件/改文件自动失效）
fn video_key(video: &Path) -> String {
    let meta = std::fs::metadata(video).ok();
    let len = meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let mtime = meta
        .as_ref()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("{}|{}|{}", video.to_string_lossy().to_lowercase(), len, mtime)
}

pub fn cache_path(video: &Path) -> PathBuf {
    sj_core::data_dir().join("srt_cache").join(format!("{:016x}.json", fnv1a(&video_key(video))))
}

pub fn read_cache(video: &Path) -> Option<Vec<Segment>> {
    let p = cache_path(video);
    if p.is_file() {
        read_srt_json(&p)
    } else {
        None
    }
}

pub fn write_cache(video: &Path, segs: &[Segment]) -> Option<PathBuf> {
    if segs.is_empty() {
        return None;
    }
    let p = cache_path(video);
    // 原版 SubtitleService.SaveCache：缓存保留 3 位小数（Precision 1 位只用于 srt.json 导出）
    write_items(&p, segs, 3).ok()?;
    Some(p)
}

// ---------------------------------------------------------------- gaixie_video.json

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GaixieItem {
    pub id: usize,
    #[serde(rename = "type")]
    pub kind: String,
    pub content: String,
    pub sta: f64,
    pub end: f64,
    pub duration: f64,
}

/// 原版 `RunAnalysisAsync` 落盘的 `gaixie_video.json`：`[{id,type,content,sta,end,duration}]`
pub fn write_gaixie_json(path: &Path, segs: &[(f64, f64, String, String)]) -> Result<()> {
    let items: Vec<GaixieItem> = segs
        .iter()
        .enumerate()
        .map(|(i, (sta, end, kind, text))| GaixieItem {
            id: i + 1,
            kind: kind.clone(),
            content: text.trim().to_string(),
            sta: (sta * 10.0).round() / 10.0,
            end: (end * 10.0).round() / 10.0,
            duration: ((end - sta) * 100.0).round() / 100.0,
        })
        .collect();
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    std::fs::write(path, serde_json::to_string_pretty(&items)?)
        .with_context(|| format!("写改写分析 JSON 失败：{}", path.display()))
}

// ---------------------------------------------------------------- 片段归类缓存（原版 VideoDatabase.GetGaixieAnalysis / SaveGaixieAnalysis）

/// 原版 `VideoDatabase` 按视频路径缓存 `gaixie` 归类结果；这里键 = 路径 + 大小 + mtime
fn gaixie_cache_path(video: &Path) -> PathBuf {
    sj_core::data_dir().join("gaixie_cache").join(format!("{:016x}.json", fnv1a(&video_key(video))))
}

/// 原版 `RunAnalysisAsync` 开头的命中逻辑：`GetGaixieAnalysis(videoPath)` → 反序列化非空即直接复用
/// （原版只按路径缓存；这里换文件/改文件会自动失效）
pub fn read_gaixie_cache(video: &Path) -> Option<Vec<(f64, f64, String, String)>> {
    let p = gaixie_cache_path(video);
    if !p.is_file() {
        return None;
    }
    let raw = std::fs::read_to_string(&p).ok()?;
    let items: Vec<GaixieItem> = serde_json::from_str(&raw).ok()?;
    let out: Vec<(f64, f64, String, String)> = items.into_iter().map(|it| (it.sta, it.end, it.kind, it.content)).collect();
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// 原版 `VideoDatabase.SaveGaixieAnalysis(videoPath, json)`：归类完成后覆盖保存
pub fn write_gaixie_cache(video: &Path, segs: &[(f64, f64, String, String)]) -> Option<PathBuf> {
    if segs.is_empty() {
        return None;
    }
    let p = gaixie_cache_path(video);
    write_gaixie_json(&p, segs).ok()?;
    Some(p)
}

// ---------------------------------------------------------------- 识别入口

pub struct AsrCfg<'a> {
    /// local | volcano
    pub subtitle_source: &'a str,
    pub zimu_api_key: &'a str,
    pub zimu_resource_id: &'a str,
    /// 算力平台 Key（上传音频用）
    pub upload_key: &'a str,
    pub local_url: &'a str,
    pub engine: &'a str,
}

/// 原版 `ZimuPeizhiConfig.IsVolcano && !ApiKey.isEmpty()` 才走火山，否则回退本机
pub fn use_volcano(source: &str, zimu_api_key: &str) -> bool {
    source.trim() == "volcano" && !zimu_api_key.trim().is_empty()
}

pub fn describe(source: &str, zimu_api_key: &str, engine: &str) -> String {
    if use_volcano(source, zimu_api_key) {
        "火山字幕识别（openspeech bigmodel）".into()
    } else if source.trim() == "volcano" {
        format!(
            "选的是火山字幕提取但未配置火山 ApiKey，已回退本机 {}",
            if engine == "sensevoice" { "SenseVoice" } else { "Whisper" }
        )
    } else {
        format!("本机 {}", if engine == "sensevoice" { "SenseVoice" } else { "Whisper" })
    }
}

/// 识别一条视频：火山 / 本机，返回（时间段列表，引擎名）
pub async fn recognize_file(ffmpeg: &Path, input: &Path, cfg: &AsrCfg<'_>, work: &Path) -> Result<(Vec<Segment>, String)> {
    std::fs::create_dir_all(work).ok();
    if use_volcano(cfg.subtitle_source, cfg.zimu_api_key) {
        // 原版 RecognizeViaVolcanoAsync：`-i video -vn -acodec mp3 audio.mp3` 再提交火山
        let audio = work.join("audio.mp3");
        let args: Vec<String> = vec![
            "-hide_banner".into(), "-loglevel".into(), "error".into(), "-y".into(),
            "-i".into(), input.to_string_lossy().to_string(),
            "-vn".into(), "-acodec".into(), "mp3".into(),
            audio.to_string_lossy().to_string(),
        ];
        crate::ff::run_ff(ffmpeg, None, &args, "提取音频（火山字幕识别）").await?;
        if !audio.is_file() {
            bail!("音频提取失败。");
        }
        let acfg = sj_ai::VolcanoAsrCfg {
            api_key: cfg.zimu_api_key.trim().to_string(),
            resource_id: cfg.zimu_resource_id.trim().to_string(),
            upload_key: cfg.upload_key.trim().to_string(),
            upload_url: String::new(),
        };
        let out = sj_ai::volcano_asr(&acfg, &audio).await.context("火山字幕识别失败")?;
        if out.segments.is_empty() {
            bail!("火山字幕识别结果为空。");
        }
        return Ok((out.segments, "火山ASR".into()));
    }
    let wav = work.join("audio.wav");
    sj_media::extract_audio(ffmpeg, input, &wav).await.context("抽音失败")?;
    let out = sj_ai::transcribe(cfg.local_url, &wav).await?;
    if out.segments.is_empty() {
        bail!("本地字幕识别结果为空，请确认视频包含语音。");
    }
    let eng = if cfg.engine == "sensevoice" { "SenseVoice" } else { "Whisper" };
    Ok((out.segments, eng.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_srt_basic() {
        let srt = "1\r\n00:00:01,000 --> 00:00:02,500\r\n第一句\r\n台词\r\n\r\n2\r\n00:00:03.200 --> 00:00:04.000\r\n第二句\r\n";
        let segs = parse_srt(srt);
        assert_eq!(segs.len(), 2);
        assert!((segs[0].start - 1.0).abs() < 1e-9);
        assert!((segs[0].end - 2.5).abs() < 1e-9);
        assert_eq!(segs[0].text, "第一句 台词");
        assert!((segs[1].start - 3.2).abs() < 1e-9);
        assert_eq!(segs[1].text, "第二句");
    }

    #[test]
    fn parse_srt_garbage_is_empty() {
        assert!(parse_srt("没有时间轴的文本\n\n随便两行").is_empty());
    }

    #[test]
    fn srt_json_roundtrip() {
        let dir = std::env::temp_dir().join(format!("sj_asr_rec_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("srt.json");
        let segs = vec![
            Segment { start: 0.04, end: 1.26, text: "第一句".into() },
            Segment { start: 1.3, end: 1.3, text: "空段".into() },
        ];
        write_srt_json(&p, &segs).unwrap();
        let back = read_srt_json(&p).unwrap();
        assert_eq!(back.len(), 1);
        assert!((back[0].start - 0.0).abs() < 1e-9);
        assert!((back[0].end - 1.3).abs() < 1e-9);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn gaixie_json_shape() {
        let dir = std::env::temp_dir().join(format!("sj_asr_rec_g_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("gaixie_video.json");
        write_gaixie_json(&p, &[(0.0, 2.34, "narration".into(), " 你好 ".into())]).unwrap();
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        let it = &v.as_array().unwrap()[0];
        assert_eq!(it["id"], 1);
        assert_eq!(it["type"], "narration");
        assert_eq!(it["content"], "你好");
        assert_eq!(it["duration"], 2.34);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cache_json_keeps_3_decimals() {
        let dir = std::env::temp_dir().join(format!("sj_asr_rec_c_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("cache.json");
        write_items(&p, &[Segment { start: 0.042, end: 1.236, text: "x".into() }], 3).unwrap();
        let back = read_srt_json(&p).unwrap();
        assert!((back[0].start - 0.042).abs() < 1e-9);
        assert!((back[0].end - 1.236).abs() < 1e-9);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn gaixie_cache_roundtrip() {
        let dir = std::env::temp_dir().join(format!("sj_gx_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let v = dir.join("v.mp4");
        std::fs::write(&v, b"x").unwrap();
        let segs = vec![
            (0.0, 2.5, "narration".to_string(), "你好".to_string()),
            (2.5, 4.0, "srt".to_string(), "对话".to_string()),
        ];
        let p = write_gaixie_cache(&v, &segs).unwrap();
        let back = read_gaixie_cache(&v).unwrap();
        assert_eq!(back.len(), 2);
        assert_eq!(back[1].2, "srt");
        assert_eq!(back[1].3, "对话");
        let _ = std::fs::remove_file(p);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn volcano_gate() {
        assert!(!use_volcano("volcano", ""));
        assert!(use_volcano("volcano", "k"));
        assert!(!use_volcano("local", "k"));
    }
}