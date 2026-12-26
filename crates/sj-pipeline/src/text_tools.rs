//! 工具页「批量提取视频文案」（原版 `ToolsTextExtract`）与「批量提取音频文案」（原版 `ToolsAudioToTxt`）。
//!
//! 视频文案：链接 → `Fcuntion_TextExtract`（model_code=`text_extract`）提交 → 每 3s 轮询
//! `Fcuntion_GetTextExtract` 直到 `data.status=completed` → 落 `文案_{序号}.txt`（UTF-8）。
//! 音频文案：mp3/mp4 → 本机 Whisper / 火山 ASR（`asr_rec::recognize_file`，>2h 自动拆两段）→
//! 按 `txt`（换行/不换行）/ `srt` 输出到源文件同目录（原版 `SaveResult`）。

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::asr_rec::{self, AsrCfg};

// ---------------------------------------------------------------- 视频文案（ToolsTextExtract）

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextExtractItem {
    pub index: usize,
    pub link: String,
    #[serde(default)]
    pub task_id: String,
    pub status: String,
    #[serde(default)]
    pub saved: String,
}

/// 原版 `SplitLinks`：按 `\r\n` / `\n` / `\r` 切行、去空白、丢空行。
pub fn split_links(text: &str) -> Vec<String> {
    text.split(['\r', '\n'])
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .collect()
}

/// 原版 `文案_{Index}.txt` 命名。
pub fn text_out_name(index: usize) -> String {
    format!("文案_{index}.txt")
}

/// 原版 `SingleResultText.Text = content 为空 ? "（未提取到文案）" : content`
pub fn display_content(content: &str) -> String {
    if content.trim().is_empty() {
        "（未提取到文案）".into()
    } else {
        content.to_string()
    }
}

pub async fn run_link(index: usize, link: &str, key: &str, save_dir: &Path) -> Result<(TextExtractItem, String)> {
    let task_id = sj_ai::text_extract_submit("text_extract", key, link).await?;
    let content = sj_ai::text_extract_poll(&task_id).await?;
    std::fs::create_dir_all(save_dir).ok();
    let out = save_dir.join(text_out_name(index));
    std::fs::write(&out, &content).map_err(|e| anyhow::anyhow!("写入 {} 失败：{e}", out.display()))?;
    let item = TextExtractItem {
        index,
        link: link.to_string(),
        task_id,
        status: format!("文案保存至：{}", out.display()),
        saved: out.to_string_lossy().to_string(),
    };
    Ok((item, content))
}

// ---------------------------------------------------------------- 音频文案（ToolsAudioToTxt）

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioToTxtOpts {
    /// `txt` | `srt`
    #[serde(default = "d_txt")]
    pub format: String,
    /// 原版「加标点」开关（只有火山/模型自己带标点，这里保留字段与语义）
    #[serde(default)]
    pub punctuation: bool,
    /// 原版「换行」开关（txt 每条字幕一行；否则连成一段）
    #[serde(default = "d_true")]
    pub line_break: bool,
}
fn d_txt() -> String {
    "txt".into()
}
fn d_true() -> bool {
    true
}
impl Default for AudioToTxtOpts {
    fn default() -> Self {
        Self { format: d_txt(), punctuation: false, line_break: true }
    }
}

/// 原版 `BuildLocalResultText`：srt 逐条编号 + `HH:MM:SS,mmm --> HH:MM:SS,mmm`，txt 按换行开关拼接（跳过空文本）。
pub fn build_result_text(items: &[(f64, f64, String)], opts: &AudioToTxtOpts) -> String {
    if opts.format == "srt" {
        let mut s = String::new();
        let mut n = 1;
        for (start, end, text) in items {
            if text.trim().is_empty() {
                continue;
            }
            s.push_str(&format!(
                "{n}\n{} --> {}\n{}\n\n",
                srt_time(*start),
                srt_time(*end),
                text.trim()
            ));
            n += 1;
        }
        return s.trim_end().to_string();
    }
    let joined: Vec<&str> = items
        .iter()
        .map(|(_, _, t)| t.trim())
        .filter(|t| !t.is_empty())
        .collect();
    if opts.line_break {
        joined.join("\n")
    } else {
        joined.join("")
    }
}

/// 原版 `{Hours:00}:{Minutes:00}:{Seconds:00},{Milliseconds:000}`
pub fn srt_time(sec: f64) -> String {
    let total_ms = (sec.max(0.0) * 1000.0).round() as i64;
    let ms = total_ms % 1000;
    let total_s = total_ms / 1000;
    format!("{:02}:{:02}:{:02},{:03}", total_s / 3600, (total_s % 3600) / 60, total_s % 60, ms)
}

/// 原版 `SaveResult`：源文件同目录、同主名，扩展名 `.srt` / `.txt`。
pub fn result_path(src: &Path, format: &str) -> PathBuf {
    let ext = if format == "srt" { "srt" } else { "txt" };
    src.with_extension(ext)
}

/// 识别一个 mp3/mp4 并按选项落盘，返回（输出路径，条目数，引擎名）
pub async fn run_audio_file(
    ffmpeg: &Path,
    src: &Path,
    opts: &AudioToTxtOpts,
    cfg: &AsrCfg<'_>,
    work: &Path,
) -> Result<(PathBuf, usize, String)> {
    let (segs, engine) = asr_rec::recognize_file(ffmpeg, src, cfg, work).await?;
    if segs.is_empty() {
        bail!("未识别到任何语音内容");
    }
    let rows: Vec<(f64, f64, String)> = segs.iter().map(|s| (s.start, s.end, s.text.clone())).collect();
    let text = build_result_text(&rows, opts);
    let out = result_path(src, &opts.format);
    std::fs::write(&out, text.as_bytes()).map_err(|e| anyhow::anyhow!("写入 {} 失败：{e}", out.display()))?;
    Ok((out, rows.len(), engine))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_links_trims_and_drops_empty() {
        let v = split_links(" https://a\r\n\r\n https://b \n\nhttps://c\r");
        assert_eq!(v, vec!["https://a", "https://b", "https://c"]);
        assert!(split_links("   ").is_empty());
    }

    #[test]
    fn srt_time_formats_millis() {
        assert_eq!(srt_time(0.0), "00:00:00,000");
        assert_eq!(srt_time(3661.234), "01:01:01,234");
    }

    #[test]
    fn build_text_txt_modes() {
        let rows = vec![
            (0.0, 1.0, "第一句".to_string()),
            (1.0, 2.0, "  ".to_string()),
            (2.0, 3.0, "第二句".to_string()),
        ];
        let line = AudioToTxtOpts::default();
        assert_eq!(build_result_text(&rows, &line), "第一句\n第二句");
        let inline = AudioToTxtOpts { line_break: false, ..Default::default() };
        assert_eq!(build_result_text(&rows, &inline), "第一句第二句");
    }

    #[test]
    fn build_text_srt_shape() {
        let rows = vec![(0.0, 1.5, "你好".to_string()), (1.5, 2.0, "".to_string())];
        let o = AudioToTxtOpts { format: "srt".into(), ..Default::default() };
        assert_eq!(build_result_text(&rows, &o), "1\n00:00:00,000 --> 00:00:01,500\n你好");
    }

    #[test]
    fn names_and_paths() {
        assert_eq!(text_out_name(3), "文案_3.txt");
        assert_eq!(result_path(Path::new("C:/a/b.mp4"), "txt"), PathBuf::from("C:/a/b.txt"));
        assert_eq!(result_path(Path::new("C:/a/b.mp3"), "srt"), PathBuf::from("C:/a/b.srt"));
        assert_eq!(display_content(""), "（未提取到文案）");
    }
}
