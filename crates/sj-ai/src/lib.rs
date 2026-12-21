//! sj-ai —— 三个 AI 通道的客户端：字幕识别（:6020）、配音合成（:6010）、文案改写（OpenAI 兼容）。

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::Duration;

fn norm(base: &str) -> String {
    base.trim().trim_end_matches('/').to_string()
}

fn client(timeout_secs: u64) -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .pool_idle_timeout(Duration::from_secs(30))
        .build()
        .context("创建 HTTP 客户端失败")
}

// ---------------------------------------------------------------- 健康检查

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Health {
    pub name: String,
    pub url: String,
    pub online: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

pub async fn check(name: &str, base: &str) -> Health {
    if base.trim().is_empty() {
        return Health { name: name.into(), url: base.into(), online: false, detail: Some("未配置".into()) };
    }
    let url = format!("{}/health", norm(base));
    let res = match client(3).map(|c| c.get(&url).send()) {
        Ok(fut) => fut.await,
        Err(e) => {
            return Health { name: name.into(), url, online: false, detail: Some(e.to_string()) };
        }
    };
    match res {
        Ok(r) if r.status().is_success() => {
            let body = r.text().await.unwrap_or_default();
            let detail = serde_json::from_str::<serde_json::Value>(&body)
                .ok()
                .map(|v| v.to_string())
                .unwrap_or(body.chars().take(200).collect());
            Health { name: name.into(), url, online: true, detail: Some(detail) }
        }
        Ok(r) => Health { name: name.into(), url, online: false, detail: Some(format!("HTTP {}", r.status())) },
        Err(e) => Health { name: name.into(), url, online: false, detail: Some(e.to_string()) },
    }
}

// ---------------------------------------------------------------- 字幕识别

#[derive(Debug, Clone, Serialize, Deserialize)]
struct AsrRaw {
    #[serde(default)]
    language: String,
    #[serde(default)]
    segments: Vec<sj_media::Segment>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AsrOut {
    pub language: String,
    pub segments: Vec<sj_media::Segment>,
}

impl AsrOut {
    pub fn full_text(&self) -> String {
        self.segments
            .iter()
            .map(|s| s.text.trim())
            .collect::<Vec<_>>()
            .join("")
    }
}

/// POST {base}/transcribe  {"path": "..."} → {language, segments}
pub async fn transcribe(base: &str, wav: &Path) -> Result<AsrOut> {
    if base.trim().is_empty() {
        bail!("未配置字幕识别服务地址");
    }
    if !wav.is_file() {
        bail!("音频文件不存在: {}", wav.display());
    }
    let url = format!("{}/transcribe", norm(base));
    let body = serde_json::json!({ "path": wav.to_string_lossy() });
    let c = client(1800)?;
    let r = c.post(&url).json(&body).send().await.with_context(|| format!("请求 {url} 失败"))?;
    if !r.status().is_success() {
        let code = r.status();
        let text = r.text().await.unwrap_or_default();
        bail!("字幕识别失败 HTTP {code}: {}", text.chars().take(300).collect::<String>());
    }
    let raw: AsrRaw = r.json().await.context("字幕识别返回解析失败")?;
    let mut segs = raw.segments;
    // 过滤空段并修正时间轴倒挂
    segs.retain(|s| !s.text.trim().is_empty() && s.end > s.start);
    for s in segs.iter_mut() {
        if s.end <= s.start {
            s.end = s.start + 0.5;
        }
    }
    Ok(AsrOut { language: raw.language, segments: segs })
}

// ---------------------------------------------------------------- 配音合成

/// POST {base}/tts {"text","spk_audio_path","prompt_text","speed"} → wav 字节
pub async fn tts(base: &str, text: &str, spk_audio: &str, prompt_text: &str, speed: f32) -> Result<Vec<u8>> {
    if base.trim().is_empty() {
        bail!("未配置配音服务地址");
    }
    if text.trim().is_empty() {
        bail!("配音文本为空");
    }
    let url = format!("{}/tts", norm(base));
    let body = serde_json::json!({
        "text": text,
        "spk_audio_path": spk_audio,
        "prompt_text": prompt_text,
        "speed": speed,
    });
    let c = client(1800)?;
    let r = c.post(&url).json(&body).send().await.with_context(|| format!("请求 {url} 失败"))?;
    if !r.status().is_success() {
        let code = r.status();
        let text = r.text().await.unwrap_or_default();
        bail!("配音失败 HTTP {code}: {}", text.chars().take(300).collect::<String>());
    }
    let bytes = r.bytes().await.context("读取配音结果失败")?;
    if bytes.len() < 44 {
        bail!("配音返回内容过短（{} 字节），可能合成失败", bytes.len());
    }
    Ok(bytes.to_vec())
}

// ---------------------------------------------------------------- 文案改写

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatOpts {
    pub base: String,
    pub key: String,
    pub model: String,
    pub system: String,
    pub user: String,
    pub temperature: f32,
}

#[derive(Debug, Deserialize)]
struct ChatResp {
    choices: Vec<Choice>,
}
#[derive(Debug, Deserialize)]
struct Choice {
    message: Msg,
}
#[derive(Debug, Deserialize)]
struct Msg {
    #[serde(default)]
    content: String,
}

/// OpenAI 兼容 /chat/completions
pub async fn chat(o: &ChatOpts) -> Result<String> {
    if o.base.trim().is_empty() || o.key.trim().is_empty() {
        bail!("未配置文案模型（base/key 为空）");
    }
    let url = format!("{}/chat/completions", norm(&o.base));
    let body = serde_json::json!({
        "model": o.model,
        "temperature": o.temperature,
        "messages": [
            {"role": "system", "content": o.system},
            {"role": "user", "content": o.user},
        ],
    });
    let c = client(300)?;
    let r = c
        .post(&url)
        .bearer_auth(&o.key)
        .json(&body)
        .send()
        .await
        .with_context(|| format!("请求 {url} 失败"))?;
    if !r.status().is_success() {
        let code = r.status();
        let text = r.text().await.unwrap_or_default();
        bail!("文案模型返回 HTTP {code}: {}", text.chars().take(300).collect::<String>());
    }
    let resp: ChatResp = r.json().await.context("文案模型返回解析失败")?;
    let content = resp
        .choices
        .first()
        .map(|c| c.message.content.trim().to_string())
        .unwrap_or_default();
    if content.is_empty() {
        bail!("文案模型返回空内容");
    }
    Ok(content)
}

// ---------------------------------------------------------------- 火山配音（原版默认配音方式）

/// 极简 base64 解码（避免引入额外依赖）
fn b64_decode(s: &str) -> Result<Vec<u8>> {
    const TBL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut map = [255u8; 256];
    for (i, c) in TBL.iter().enumerate() {
        map[*c as usize] = i as u8;
    }
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let mut buf = 0u32;
    let mut bits = 0u32;
    for c in s.bytes() {
        if c == b'=' || c == b'\n' || c == b'\r' || c == b' ' {
            continue;
        }
        let v = map[c as usize];
        if v == 255 {
            bail!("base64 含非法字符");
        }
        buf = (buf << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
        }
    }
    Ok(out)
}

pub struct VolcanoTts {
    pub app_id: String,
    pub token: String,
    pub cluster: String,
    pub voice_type: String,
    pub speed: f32,
    pub pitch: f32,
    pub volume: f32,
    /// wav | mp3
    pub encoding: String,
}

/// 调用火山引擎语音合成（Bearer;token），返回音频字节
pub async fn volcano_tts(p: &VolcanoTts, text: &str) -> Result<Vec<u8>> {
    if p.app_id.trim().is_empty() || p.token.trim().is_empty() {
        bail!("火山配音未配置 appid/token");
    }
    if text.trim().is_empty() {
        bail!("配音文本为空");
    }
    let url = "https://openspeech.bytedance.com/api/v1/tts";
    let body = serde_json::json!({
        "app": {"appid": p.app_id, "token": p.token, "cluster": p.cluster},
        "user": {"uid": "sujian-rust"},
        "audio": {
            "voice_type": p.voice_type,
            "encoding": p.encoding,
            "speed_ratio": p.speed,
            "pitch_ratio": p.pitch,
            "volume_ratio": p.volume,
            "rate": 24000,
        },
        "request": {"reqid": format!("{}-{}", std::process::id(), text.len()), "text": text, "operation": "query"}
    });
    let c = client(180)?;
    let r = c
        .post(url)
        .header("Authorization", format!("Bearer;{}", p.token))
        .json(&body)
        .send()
        .await
        .context("请求火山配音失败")?;
    let raw: serde_json::Value = r.json().await.context("火山配音返回非 JSON")?;
    let code = raw["code"].as_i64().unwrap_or(-1);
    if code != 3000 {
        bail!(
            "火山配音失败 code={} msg={}",
            code,
            raw["message"].as_str().unwrap_or("")
        );
    }
    let data = raw["data"].as_str().context("火山配音返回缺少 data")?;
    let bytes = b64_decode(data)?;
    if bytes.len() < 100 {
        bail!("火山配音返回音频过短（{} 字节）", bytes.len());
    }
    Ok(bytes)
}

#[cfg(test)]
mod b64_tests {
    use super::*;

    #[test]
    fn decodes_padding() {
        assert_eq!(b64_decode("YQ==").unwrap(), b"a".to_vec());
        assert_eq!(b64_decode("YWI=").unwrap(), b"ab".to_vec());
        assert_eq!(b64_decode("YWJj").unwrap(), b"abc".to_vec());
    }
}

// ---------------------------------------------------------------- 配音员目录（与原版一致）

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VoiceItem {
    pub name: String,
    pub code: String,
    pub desc: String,
}

/// 原版「配音管理」里的默认配音员列表（火山 voice_type）
pub fn voice_catalog() -> Vec<VoiceItem> {
    let d = "中文 · 支持30+语种识别";
    let v = |n: &str, c: &str| VoiceItem { name: n.into(), code: c.into(), desc: d.into() };
    vec![
        v("小何 2.0", "zh_female_xiaohe_uranus_bigtts"),
        v("Vivi 2.0", "zh_female_vv_uranus_bigtts"),
        v("清新女声 2.0", "zh_female_qingxin_uranus_bigtts"),
        v("甜美小源 2.0", "zh_female_tianmeixiaoyuan_uranus_bigtts"),
        v("甜美桃子 2.0", "zh_female_tianmeitaozi_uranus_bigtts"),
        v("爽快思思 2.0", "zh_female_shuangkuaisisi_uranus_bigtts"),
        v("邻家女孩 2.0", "zh_female_linjianvhai_uranus_bigtts"),
        v("魅力女友 2.0", "zh_female_meilinvyou_uranus_bigtts"),
    ]
}

// ---------------------------------------------------------------- 文本处理（本地，不花 token）

/// 把长文按句末标点切成句子，并给出估算时长
pub fn split_sentences(text: &str, max_len: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let enders = ['。', '！', '？', '；', '!', '?', ';', '\n'];
    for ch in text.chars() {
        cur.push(ch);
        let is_end = enders.contains(&ch);
        if is_end || cur.chars().count() >= max_len {
            let t = cur.trim().trim_matches(|c: char| c.is_ascii_punctuation()).trim();
            if t.chars().count() >= 2 {
                out.push(t.to_string());
            }
            cur.clear();
        }
    }
    let rest = cur.trim();
    if rest.chars().count() >= 2 {
        out.push(rest.to_string());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_by_punct() {
        let s = "第一句话说完了。第二句短一些！第三句";
        let v = split_sentences(s, 60);
        assert_eq!(v.len(), 3);
        assert!(v[0].starts_with("第一句"));
    }

    #[test]
    fn split_respects_max_len() {
        let s = "啊".repeat(100);
        let v = split_sentences(&s, 20);
        assert!(v.len() >= 3);
        assert!(v.iter().all(|x| x.chars().count() <= 21));
    }

    #[test]
    fn norm_strips_slash() {
        assert_eq!(norm("http://127.0.0.1:6010/"), "http://127.0.0.1:6010");
    }
}
