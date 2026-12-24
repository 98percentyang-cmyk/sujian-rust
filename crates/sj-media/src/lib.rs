//! sj-media —— ffmpeg / ffprobe 封装、单趟滤镜图、字幕文件生成、进度解析。

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, BufReader};

pub mod plan;
pub use plan::{
    build_plan_args, enhance_quality, extract_frame, font_file, make_cover, merge_videos,
    remove_watermark, triple_cover, write_textfile, ComposePlan, CoverText, DedupFlags, MaskSpec,
    PipSpec, SweepSpec,
};

// ---------------------------------------------------------------- 媒体探测

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MediaInfo {
    pub path: String,
    pub duration: f64,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub vcodec: String,
    pub acodec: String,
    pub has_audio: bool,
    pub size_bytes: u64,
}

impl MediaInfo {
    pub fn brief(&self) -> String {
        format!(
            "{}x{} · {:.1}s · {:.2}fps · {} · {}",
            self.width,
            self.height,
            self.duration,
            self.fps,
            self.vcodec,
            if self.has_audio { &self.acodec } else { "无音轨" }
        )
    }
}

fn parse_rate(s: &str) -> f64 {
    if let Some((a, b)) = s.split_once('/') {
        let a: f64 = a.parse().unwrap_or(0.0);
        let b: f64 = b.parse().unwrap_or(0.0);
        if b > 0.0 {
            return a / b;
        }
    }
    s.parse().unwrap_or(0.0)
}

/// 用 ffprobe 读取媒体信息
pub fn probe(ffprobe: &Path, file: &Path) -> Result<MediaInfo> {
    if !file.is_file() {
        bail!("文件不存在: {}", file.display());
    }
    let out = std::process::Command::new(ffprobe)
        .args([
            "-v",
            "error",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
        ])
        .arg(file)
        .output()
        .with_context(|| format!("调用 ffprobe 失败: {}", ffprobe.display()))?;

    if !out.status.success() {
        bail!(
            "ffprobe 返回失败: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }

    let v: Value = serde_json::from_slice(&out.stdout).context("ffprobe 输出不是合法 JSON")?;
    let mut info = MediaInfo {
        path: file.to_string_lossy().to_string(),
        size_bytes: std::fs::metadata(file).map(|m| m.len()).unwrap_or(0),
        ..Default::default()
    };

    info.duration = v["format"]["duration"]
        .as_str()
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(0.0);

    if let Some(streams) = v["streams"].as_array() {
        for s in streams {
            match s["codec_type"].as_str().unwrap_or("") {
                "video" if info.width == 0 => {
                    info.width = s["width"].as_u64().unwrap_or(0) as u32;
                    info.height = s["height"].as_u64().unwrap_or(0) as u32;
                    info.vcodec = s["codec_name"].as_str().unwrap_or("?").to_string();
                    info.fps = s["avg_frame_rate"]
                        .as_str()
                        .map(parse_rate)
                        .filter(|f| *f > 0.0)
                        .or_else(|| s["r_frame_rate"].as_str().map(parse_rate))
                        .unwrap_or(0.0);
                    if info.duration <= 0.0 {
                        info.duration = s["duration"]
                            .as_str()
                            .and_then(|x| x.parse::<f64>().ok())
                            .unwrap_or(0.0);
                    }
                }
                "audio" => {
                    info.has_audio = true;
                    info.acodec = s["codec_name"].as_str().unwrap_or("?").to_string();
                }
                _ => {}
            }
        }
    }

    if info.width == 0 {
        bail!("不是有效视频文件（未找到视频流）: {}", file.display());
    }
    Ok(info)
}

// ---------------------------------------------------------------- 编码器

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Encoder {
    Nvenc,
    Qsv,
    Amf,
    X264,
}

impl Encoder {
    pub fn name(&self) -> &'static str {
        match self {
            Encoder::Nvenc => "h264_nvenc",
            Encoder::Qsv => "h264_qsv",
            Encoder::Amf => "h264_amf",
            Encoder::X264 => "libx264",
        }
    }
    pub fn label(&self) -> &'static str {
        match self {
            Encoder::Nvenc => "NVENC 显卡编码",
            Encoder::Qsv => "QSV 核显编码",
            Encoder::Amf => "AMF 显卡编码",
            Encoder::X264 => "x264 CPU 编码",
        }
    }
    pub fn from_name(s: &str) -> Option<Self> {
        match s {
            "nvenc" => Some(Encoder::Nvenc),
            "qsv" => Some(Encoder::Qsv),
            "amf" => Some(Encoder::Amf),
            "cpu" | "x264" => Some(Encoder::X264),
            _ => None,
        }
    }
}

/// 列出 ffmpeg 支持的编码器（返回原始文本，用于展示与判定）
pub fn list_encoders(ffmpeg: &Path) -> Result<String> {
    let out = std::process::Command::new(ffmpeg)
        .args(["-hide_banner", "-encoders"])
        .output()
        .with_context(|| format!("调用 ffmpeg 失败: {}", ffmpeg.display()))?;
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

/// 按优先级挑编码器：pref 为 auto 时 NVENC → QSV → AMF → x264
pub fn pick_encoder(encoders_text: &str, pref: &str) -> Encoder {
    let has = |n: &str| encoders_text.contains(n);
    if let Some(forced) = Encoder::from_name(pref) {
        return match forced {
            Encoder::Nvenc if !has("h264_nvenc") => Encoder::X264,
            Encoder::Qsv if !has("h264_qsv") => Encoder::X264,
            Encoder::Amf if !has("h264_amf") => Encoder::X264,
            other => other,
        };
    }
    if has("h264_nvenc") {
        Encoder::Nvenc
    } else if has("h264_qsv") {
        Encoder::Qsv
    } else if has("h264_amf") {
        Encoder::Amf
    } else {
        Encoder::X264
    }
}

// ---------------------------------------------------------------- 抽音

/// 抽 16k 单声道 wav（送 ASR）
pub async fn extract_audio(ffmpeg: &Path, input: &Path, wav: &Path) -> Result<()> {
    if let Some(dir) = wav.parent() {
        tokio::fs::create_dir_all(dir).await.ok();
    }
    let out = tokio::process::Command::new(ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
        .arg(input)
        .args(["-vn", "-ac", "1", "-ar", "16000", "-c:a", "pcm_s16le"])
        .arg(wav)
        .output()
        .await
        .context("启动 ffmpeg 抽音失败")?;
    if !out.status.success() {
        bail!("抽音失败: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(())
}

// ---------------------------------------------------------------- 字幕

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Segment {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

fn srt_time(t: f64) -> String {
    let t = t.max(0.0);
    let h = (t / 3600.0) as u32;
    let m = ((t % 3600.0) / 60.0) as u32;
    let s = (t % 60.0) as u32;
    let ms = ((t - t.floor()) * 1000.0).round() as u32;
    format!("{:02}:{:02}:{:02},{:03}", h, m, s, ms.min(999))
}

pub fn ass_time(t: f64) -> String {
    let t = t.max(0.0);
    let h = (t / 3600.0) as u32;
    let m = ((t % 3600.0) / 60.0) as u32;
    let s = (t % 60.0) as u32;
    let cs = ((t - t.floor()) * 100.0).round() as u32;
    format!("{}:{:02}:{:02}.{:02}", h, m, s, cs.min(99))
}

pub fn write_srt(segments: &[Segment], path: &Path) -> Result<()> {
    let mut s = String::new();
    for (i, seg) in segments.iter().enumerate() {
        s.push_str(&format!(
            "{}\n{} --> {}\n{}\n\n",
            i + 1,
            srt_time(seg.start),
            srt_time(seg.end),
            seg.text.trim()
        ));
    }
    std::fs::write(path, s).with_context(|| format!("写入字幕失败: {}", path.display()))?;
    Ok(())
}

pub fn write_ass(segments: &[Segment], path: &Path, st: &sj_core::SubtitleStyle) -> Result<()> {
    let bold = if st.bold { -1 } else { 0 };
    let mut s = String::new();
    s.push_str("[Script Info]\nScriptType: v4.00+\nWrapStyle: 0\nScaledBorderAndShadow: yes\nPlayResX: 1080\nPlayResY: 1920\n\n");
    s.push_str("[V4+ Styles]\n");
    s.push_str("Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n");
    s.push_str(&format!(
        "Style: Default,{},{},{},&H000000FF,{},{},{},0,0,0,100,100,0,0,1,{:.1},{:.1},2,40,40,{},1\n\n",
        st.font, st.size, st.primary, st.outline_color, st.primary, bold, st.outline, st.shadow, st.margin_v
    ));
    s.push_str("[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n");
    for seg in segments {
        let text = seg.text.replace('\n', " ").replace('{', "(").replace('}', ")");
        s.push_str(&format!(
            "Dialogue: 0,{},{},Default,,0,0,0,,{}\n",
            ass_time(seg.start),
            ass_time(seg.end),
            text
        ));
    }
    std::fs::write(path, s).with_context(|| format!("写入字幕失败: {}", path.display()))?;
    Ok(())
}

/// 把路径转成 ffmpeg 滤镜里安全的写法：E:\a b\c.ass → 'E\:/a b/c.ass'
pub fn filter_path(p: &Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/").replace('\'', "");
    format!("'{}'", s.replace(':', "\\:"))
}

// ---------------------------------------------------------------- 合成（单趟）

pub struct ComposeSpec {
    pub input: PathBuf,
    pub audio: Option<PathBuf>,
    pub ass: Option<PathBuf>,
    pub output: PathBuf,
    pub encoder: Encoder,
    pub width: u32,
    pub height: u32,
    pub decode_gpu: bool,
    pub dedup: bool,
    /// 用于裁剪到音频长度（配音比画面长/短时）
    pub duration: f64,
}

/// 构造一条 filter_complex 完成：缩放 → 去重微调 → 烧字幕 → 编码
pub fn build_compose_args(spec: &ComposeSpec) -> Vec<String> {
    let mut a: Vec<String> = vec!["-hide_banner".into(), "-loglevel".into(), "error".into(), "-y".into()];

    if spec.decode_gpu {
        a.extend(["-hwaccel".into(), "cuda".into(), "-hwaccel_output_format".into(), "cuda".into()]);
    }
    a.push("-i".into());
    a.push(spec.input.to_string_lossy().to_string());
    if let Some(audio) = &spec.audio {
        a.push("-i".into());
        a.push(audio.to_string_lossy().to_string());
    }

    // 目标画布：等比缩放后居中补边，保证成片尺寸恒定（默认 1080x1920 竖屏）
    let even = |v: u32, dft: u32| {
        let v = if v >= 2 { v } else { dft };
        v - (v % 2)
    };
    let w = even(spec.width, 1080);
    let h = even(spec.height, 1920);
    let mut chain = if spec.decode_gpu {
        format!("[0:v]scale_cuda={w}:{h},hwdownload,format=nv12,setsar=1")
    } else {
        format!(
            "[0:v]scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,setsar=1"
        )
    };
    if spec.dedup {
        // 轻微的画面微调，改变指纹但不影响观感
        chain.push_str(",eq=brightness=0.012:saturation=1.04,noise=alls=3:allf=t+u");
    }
    if let Some(ass) = &spec.ass {
        chain.push_str(&format!(",ass=filename={}", filter_path(ass)));
    }
    chain.push_str("[v]");
    a.extend(["-filter_complex".into(), chain]);
    a.extend(["-map".into(), "[v]".into()]);

    if spec.audio.is_some() {
        a.extend(["-map".into(), "1:a:0".into()]);
    } else {
        a.extend(["-map".into(), "0:a:0?".into()]);
    }

    match spec.encoder {
        Encoder::Nvenc => a.extend([
            "-c:v".into(), "h264_nvenc".into(),
            "-preset".into(), "p5".into(),
            "-rc".into(), "vbr".into(),
            "-cq".into(), "21".into(),
            "-b:v".into(), "8M".into(),
            "-maxrate".into(), "12M".into(),
        ]),
        Encoder::Qsv => a.extend([
            "-c:v".into(), "h264_qsv".into(),
            "-global_quality".into(), "22".into(),
        ]),
        Encoder::Amf => a.extend([
            "-c:v".into(), "h264_amf".into(),
            "-quality".into(), "balanced".into(),
            "-qp_i".into(), "22".into(),
            "-qp_p".into(), "22".into(),
        ]),
        Encoder::X264 => a.extend([
            "-c:v".into(), "libx264".into(),
            "-preset".into(), "veryfast".into(),
            "-crf".into(), "20".into(),
        ]),
    }

    a.extend([
        "-pix_fmt".into(), "yuv420p".into(),
        "-c:a".into(), "aac".into(),
        "-b:a".into(), "192k".into(),
        "-ar".into(), "48000".into(),
        "-movflags".into(), "+faststart".into(),
    ]);
    if spec.audio.is_some() {
        a.push("-shortest".into());
    }
    a.push(spec.output.to_string_lossy().to_string());
    a
}

/// 跑 ffmpeg 并按 duration 回调进度（0.0~1.0）
pub async fn run_ffmpeg<F>(ffmpeg: &Path, args: &[String], duration: f64, mut on_pct: F) -> Result<()>
where
    F: FnMut(f32) + Send,
{
    let mut cmd = tokio::process::Command::new(ffmpeg);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    // 在参数里注入进度输出
    let mut args2: Vec<String> = Vec::with_capacity(args.len() + 4);
    let insert_at = args.len().saturating_sub(1);
    args2.extend_from_slice(&args[..insert_at]);
    args2.extend([
        "-progress".to_string(),
        "pipe:1".to_string(),
        "-nostats".to_string(),
    ]);
    args2.extend_from_slice(&args[insert_at..]);

    let mut child = {
        let mut c = tokio::process::Command::new(ffmpeg);
        c.args(&args2)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        c.spawn().context("启动 ffmpeg 失败")?
    };

    let stdout = child.stdout.take().ok_or_else(|| anyhow!("无法读取 ffmpeg 输出"))?;
    let mut lines = BufReader::new(stdout).lines();
    while let Some(line) = lines.next_line().await? {
        if let Some(v) = line.strip_prefix("out_time_ms=") {
            if let Ok(ms) = v.trim().parse::<f64>() {
                if duration > 0.0 {
                    let pct = (ms / 1_000_000.0 / duration).clamp(0.0, 1.0) as f32;
                    on_pct(pct);
                }
            }
        } else if line.starts_with("progress=end") {
            on_pct(1.0);
        }
    }

    let out = child.wait_with_output().await?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let tail: String = err.lines().rev().take(4).collect::<Vec<_>>().join(" | ");
        bail!("ffmpeg 执行失败: {}", tail);
    }
    Ok(())
}

/// 真实探测某个硬件编码器能否开起来：用 lavfi 生成 1 秒画面实际编码一次
pub async fn test_encoder(ffmpeg: &Path, enc: Encoder) -> bool {
    if enc == Encoder::X264 {
        return true;
    }
    let out = std::env::temp_dir().join(format!("sj_enc_{}.mp4", enc.name()));
    let mut args: Vec<String> = vec![
        "-hide_banner".into(), "-loglevel".into(), "error".into(), "-y".into(),
        "-f".into(), "lavfi".into(), "-i".into(),
        "testsrc=size=320x240:rate=30:duration=1".into(),
        "-c:v".into(), enc.name().into(),
    ];
    match enc {
        Encoder::Nvenc => args.extend(["-preset".into(), "p5".into()]),
        Encoder::Qsv => args.extend(["-global_quality".into(), "23".into()]),
        Encoder::Amf => args.extend(["-quality".into(), "balanced".into()]),
        Encoder::X264 => {}
    }
    args.extend(["-pix_fmt".into(), "yuv420p".into(), out.to_string_lossy().to_string()]);
    let ok = tokio::process::Command::new(ffmpeg)
        .args(&args)
        .stdin(Stdio::null())
        .output()
        .await
        .map(|o| o.status.success() && out.exists())
        .unwrap_or(false);
    let _ = std::fs::remove_file(&out);
    ok
}

/// 合并多个视频（同参数优先 concat 流拷贝，失败则重编码）
pub async fn concat_videos(ffmpeg: &Path, list_file: &Path, out: &Path) -> Result<()> {
    let o = tokio::process::Command::new(ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "concat", "-safe", "0", "-i"])
        .arg(list_file)
        .args(["-c", "copy"])
        .arg(out)
        .output()
        .await?;
    if !o.status.success() {
        bail!("合并失败: {}", String::from_utf8_lossy(&o.stderr).trim());
    }
    Ok(())
}

/// 单文件音频转码（微软配音返回 mp3，需转成 24k 单声道 wav 供后续拼接/探测）
pub async fn transcode_audio(ffmpeg: &Path, input: &Path, out: &Path, sample_rate: u32) -> Result<()> {
    let ar = sample_rate.to_string();
    let o = tokio::process::Command::new(ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
        .arg(input)
        .args(["-vn", "-ar", &ar, "-ac", "1"])
        .arg(out)
        .output()
        .await?;
    if !o.status.success() {
        bail!("音频转码失败: {}", String::from_utf8_lossy(&o.stderr).trim());
    }
    if !out.exists() || std::fs::metadata(out).map(|m| m.len()).unwrap_or(0) == 0 {
        bail!("音频转码后文件为空: {}", out.display());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_formats() {
        assert_eq!(ass_time(0.0), "0:00:00.00");
        assert_eq!(ass_time(65.5), "0:01:05.50");
        assert_eq!(srt_time(3661.25), "01:01:01,250");
    }

    #[test]
    fn filter_path_escapes_windows() {
        let p = Path::new(r"E:\a b\sub.ass");
        assert_eq!(filter_path(p), r"'E\:/a b/sub.ass'");
    }

    #[test]
    fn encoder_pick_falls_back() {
        assert_eq!(pick_encoder("h264_nvenc hevc_nvenc", "auto"), Encoder::Nvenc);
        assert_eq!(pick_encoder("libx264", "auto"), Encoder::X264);
        assert_eq!(pick_encoder("libx264", "nvenc"), Encoder::X264);
    }

    #[test]
    fn compose_has_single_filter() {
        let spec = ComposeSpec {
            input: PathBuf::from(r"D:\in.mp4"),
            audio: Some(PathBuf::from(r"D:\v.wav")),
            ass: Some(PathBuf::from(r"D:\s.ass")),
            output: PathBuf::from(r"D:\o.mp4"),
            encoder: Encoder::X264,
            width: 1080,
            height: 1920,
            decode_gpu: false,
            dedup: true,
            duration: 10.0,
        };
        let a = build_compose_args(&spec);
        let s = a.join(" ");
        assert_eq!(a.iter().filter(|x| *x == "-filter_complex").count(), 1);
        assert!(s.contains("ass=filename="));
        assert!(s.contains("-map 1:a:0"));
        assert!(s.contains("-shortest"));
    }
}
