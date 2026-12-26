//! 克隆音色清单：原版 `PeiYinDemo\CosyVoiceCopy\*.json`（本地克隆）与
//! `PeiYinDemo\AliCopy\*.json`（云端阿里克隆）。
//!
//! 原版「配音管理」在这两个平台下列出的不是固定音色表，而是**目录扫描**出来的克隆音色，
//! 每个 json 自带参考音 / 提示文本 / 云端 voice_id（`PeiyinPage.cs:736-748, 803-815`）：
//!
//! ```json
//! {"type":"cosyvoice2","name":"麦克阿瑟","voiceId":null,"audio":"麦克阿瑟.mp3","promptText":"..."}
//! ```
//!
//! 因此同一句文案，选不同克隆音色必须换该音色自己的参考音，不能全用一条全局参考音。

use serde::Deserialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Deserialize, Default)]
pub struct CloneVoice {
    #[serde(default, rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub name: String,
    #[serde(default, rename = "voiceId")]
    pub voice_id: Option<String>,
    /// 相对 json 所在目录的文件名（原版就是这么拼绝对路径）
    #[serde(default)]
    pub audio: String,
    #[serde(default, rename = "promptText")]
    pub prompt_text: Option<String>,
    /// 音频的绝对路径（扫描时按目录补全）
    #[serde(skip)]
    pub audio_path: Option<PathBuf>,
}

impl CloneVoice {
    /// 列表里显示的一行
    pub fn to_item(&self, platform: &str) -> crate::VoiceItem {
        let mut d = if platform == "AliCopy" {
            "云端克隆".to_string()
        } else {
            "本地克隆".to_string()
        };
        if let Some(v) = self.voice_id.as_deref().filter(|v| !v.trim().is_empty()) {
            let tail: String = v.chars().rev().take(6).collect::<Vec<_>>().into_iter().rev().collect();
            d.push_str(&format!(" · voice_id …{tail}"));
        }
        if let Some(a) = self.audio_path.as_ref().and_then(|p| p.file_name()) {
            d.push_str(&format!(" · 参考音 {}", a.to_string_lossy()));
        }
        crate::VoiceItem {
            name: if self.name.trim().is_empty() {
                self.audio.trim_end_matches(".mp3").to_string()
            } else {
                self.name.clone()
            },
            code: self.name.clone(),
            desc: d,
        }
    }
}

/// 扫描一个目录下的克隆音色 json（原版 `Directory.GetFiles(dir, "*.json")`）
pub fn scan_clone_dir(dir: &Path) -> Vec<CloneVoice> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else {
        return out;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.extension().map(|x| x.eq_ignore_ascii_case("json")) != Some(true) {
            continue;
        }
        let Ok(txt) = std::fs::read_to_string(&p) else {
            continue;
        };
        // 原版用 C# `File.WriteAllText(..., Encoding.UTF8)` 写的，带 BOM，serde 会直接解析失败
        let txt = txt.trim_start_matches('\u{feff}');
        let Ok(mut v) = serde_json::from_str::<CloneVoice>(txt) else {
            continue;
        };
        if v.name.trim().is_empty() {
            v.name = p
                .file_stem()
                .map(|x| x.to_string_lossy().to_string())
                .unwrap_or_default();
        }
        if !v.audio.trim().is_empty() {
            let ap = dir.join(v.audio.trim());
            if ap.is_file() {
                v.audio_path = Some(ap);
            }
        }
        out.push(v);
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// 在若干候选根目录里找 `PeiYinDemo\<sub>` 并扫出克隆音色
pub fn clone_voices(roots: &[PathBuf], sub: &str) -> Vec<CloneVoice> {
    for r in roots {
        for base in [r.join("PeiYinDemo"), r.clone()] {
            let dir = base.join(sub);
            if dir.is_dir() {
                let v = scan_clone_dir(&dir);
                if !v.is_empty() {
                    return v;
                }
            }
        }
    }
    Vec::new()
}

/// 按名字找一条克隆音色（选中的就是它自己的参考音 / voice_id）
pub fn find_clone_voice(roots: &[PathBuf], sub: &str, name: &str) -> Option<CloneVoice> {
    let want = name.trim();
    if want.is_empty() {
        return None;
    }
    clone_voices(roots, sub)
        .into_iter()
        .find(|v| v.name == want)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_reads_json_fields() {
        let dir = std::env::temp_dir().join(format!("sj_clone_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let w = dir.join("测试音色.mp3");
        std::fs::write(&w, b"x").unwrap();
        std::fs::write(
            dir.join("测试音色.json"),
            "\u{feff}{\"type\":\"cosyvoice2\",\"name\":\"测试音色\",\"voiceId\":null,\"audio\":\"测试音色.mp3\",\"promptText\":\"提示\"}",
        )
        .unwrap();
        let list = scan_clone_dir(&dir);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "测试音色");
        assert_eq!(list[0].prompt_text.as_deref(), Some("提示"));
        assert!(list[0].audio_path.is_some());
        let it = list[0].to_item("CosyVoiceCopy");
        assert!(it.desc.starts_with("本地克隆"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
