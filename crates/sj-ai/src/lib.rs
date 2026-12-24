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
    let c = client(420)?;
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
    /// 兼容 string 与 [{type:"text",text:"..."}] 两种返回形态
    #[serde(default)]
    content: serde_json::Value,
}

/// 把 content（字符串或分段数组）拍平成纯文本
fn content_text(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s.trim().to_string(),
        serde_json::Value::Array(arr) => arr
            .iter()
            .filter_map(|p| {
                let t = p.get("text").and_then(|x| x.as_str())?;
                let ty = p.get("type").and_then(|x| x.as_str()).unwrap_or("text");
                if ty == "text" || ty == "output_text" { Some(t.trim()) } else { None }
            })
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(""),
        _ => String::new(),
    }
}

/// 常见网关错误码 → 用户能看懂的话（先读上游 error.code/message，再退回按状态码猜）
fn explain(code: u16, body: &str) -> String {
    let brief: String = body.chars().take(300).collect();
    let up = serde_json::from_str::<serde_json::Value>(body).ok();
    let ecode = up
        .as_ref()
        .and_then(|v| v.pointer("/error/code").or_else(|| v.pointer("/error/type")))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let emsg = up
        .as_ref()
        .and_then(|v| v.pointer("/error/message"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let low = emsg.to_lowercase();

    if ecode.contains("model_not_found") || low.contains("none of the groups") || low.contains("model not found") {
        return format!(
            "模型名不可用：这个 Key 的分组里没有该模型的可用通道。换成中转确实支持的模型（如 gpt-6-sol、deepseek-v4.1-flash-1214），或先点「拉取模型列表」照抄名字。上游：{brief}"
        );
    }
    if low.contains("temporarily unavailable") || low.contains("overloaded") {
        return format!("模型服务临时不可用（上游故障，不是你的配置问题）。换一个模型或过几分钟重试。上游：{brief}");
    }
    if low.contains("insufficient") || low.contains("quota") || low.contains("balance") {
        return format!("额度不足：中转账户余额/额度用尽。上游：{brief}");
    }
    if ecode.contains("invalid_api_key") || low.contains("invalid api key") || low.contains("incorrect api key") {
        return format!("API Key 无效：Key 写错、被禁用或已过期。上游：{brief}");
    }
    match code {
        401 => format!("API Key 无效或未授权（HTTP 401）。上游：{brief}"),
        402 => format!("余额不足或额度用尽（HTTP 402）。上游：{brief}"),
        403 => format!("无权限访问该模型（HTTP 403）。可能 Key 未开通这个模型。上游：{brief}"),
        404 => format!("接口不存在（HTTP 404）。base 应形如 https://api.xxx.ai/v1，末尾不要带 /chat/completions。上游：{brief}"),
        429 => format!("请求过于频繁或并发超限（HTTP 429）。降低并发或稍后重试。上游：{brief}"),
        500..=599 => format!("上游服务异常（HTTP {code}），不是本地问题。稍后重试。上游：{brief}"),
        _ => format!("文案模型返回 HTTP {code}: {brief}"),
    }
}

/// GET {base}/models —— 拉中转站实际可用的模型名，避免用户猜模型名
pub async fn list_models(base: &str, key: &str) -> Result<Vec<String>> {
    if base.trim().is_empty() || key.trim().is_empty() {
        bail!("接口地址或 API Key 为空");
    }
    let mut b = norm(base);
    if let Some(i) = b.find("/chat/completions") {
        b.truncate(i);
    }
    let url = format!("{b}/models");
    let c = client(30)?;
    let r = c
        .get(&url)
        .bearer_auth(key)
        .send()
        .await
        .with_context(|| format!("请求 {url} 失败（检查网络/代理/域名）"))?;
    if !r.status().is_success() {
        let code = r.status().as_u16();
        let text = r.text().await.unwrap_or_default();
        bail!("{}", explain(code, &text));
    }
    let v: serde_json::Value = r.json().await.context("模型列表返回不是合法 JSON")?;
    let mut ids: Vec<String> = v
        .get("data")
        .and_then(|d| d.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.get("id").and_then(|i| i.as_str()).map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    if ids.is_empty() {
        bail!("模型列表为空（该 Key 可能未开通任何模型）");
    }
    ids.sort();
    ids.dedup();
    Ok(ids)
}

fn chat_url(base: &str) -> String {
    let b = norm(base);
    if b.ends_with("/chat/completions") {
        b
    } else {
        format!("{b}/chat/completions")
    }
}

/// 部分中转要求 base 带 /v1，用户常只填域名；404 时补 /v1 再试一次
fn chat_url_fallback(base: &str) -> Option<String> {
    let b = norm(base);
    if b.ends_with("/chat/completions") || b.contains("/v1") || b.ends_with("/v1/") {
        return None;
    }
    Some(format!("{b}/v1/chat/completions"))
}

/// OpenAI 兼容 /chat/completions（支持自定义 base_url，如 api.openlux.ai/v1）
pub async fn chat(o: &ChatOpts) -> Result<String> {
    chat_with_meta(o).await.map(|r| r.reply)
}

/// 与 chat 相同，但额外返回耗时/model，供「测试连接」用
pub struct ChatMeta {
    pub reply: String,
    pub url: String,
    pub ms: u128,
}

pub async fn chat_with_meta(o: &ChatOpts) -> Result<ChatMeta> {
    if o.base.trim().is_empty() || o.key.trim().is_empty() {
        bail!("未配置文案模型：接口地址或 API Key 为空");
    }
    if o.model.trim().is_empty() {
        bail!("未配置模型名（如 gpt-5.5-pro / deepseek-chat）");
    }
    let body = serde_json::json!({
        "model": o.model,
        "temperature": o.temperature,
        "messages": [
            {"role": "system", "content": o.system},
            {"role": "user", "content": o.user},
        ],
    });
    let c = client(300)?;
    let started = std::time::Instant::now();
    let mut url = chat_url(&o.base);

    // 网络抖动/网关 5xx/限流在批量场景很常见，重试 3 次（1.5s、3s 退避），
    // 否则一次抖动就会让整条片子退回原文本（实测 60s 素材上白等 168 秒）
    let mut r: Option<reqwest::Response> = None;
    let mut last_err = String::new();
    for attempt in 0..3u64 {
        let target = if attempt == 0 {
            url.clone()
        } else {
            chat_url_fallback(&o.base).unwrap_or_else(|| url.clone())
        };
        match c.post(&target).bearer_auth(&o.key).json(&body).send().await {
            Ok(resp) => {
                let code = resp.status().as_u16();
                if code == 429 || code >= 500 {
                    let text = resp.text().await.unwrap_or_default();
                    last_err = explain(code, &text);
                } else {
                    url = target;
                    r = Some(resp);
                    break;
                }
            }
            Err(e) => {
                last_err = format!("请求 {target} 失败（{e}）");
            }
        }
        if attempt < 2 {
            tokio::time::sleep(Duration::from_millis(1500 * (attempt + 1))).await;
        }
    }
    let r = r.ok_or_else(|| anyhow::anyhow!("{last_err}（已重试 3 次）"))?;

    // base 少了 /v1 造成 404 时自动补一次，避免用户被地址格式绊住
    let mut r = r;
    if r.status().as_u16() == 404 {
        if let Some(alt) = chat_url_fallback(&o.base) {
            if let Ok(r2) = c.post(&alt).bearer_auth(&o.key).json(&body).send().await {
                if r2.status().is_success() {
                    url = alt;
                    r = r2;
                }
            }
        }
    }

    if !r.status().is_success() {
        let code = r.status().as_u16();
        let text = r.text().await.unwrap_or_default();
        bail!("{}", explain(code, &text));
    }
    let resp: ChatResp = r.json().await.context("文案模型返回不是合法 JSON（可能是 HTML 错误页）")?;
    let content = resp
        .choices
        .first()
        .map(|c| content_text(&c.message.content))
        .unwrap_or_default();
    if content.is_empty() {
        bail!("文案模型返回空内容（检查模型名是否存在、或该模型只返回了推理字段）");
    }
    Ok(ChatMeta { reply: content, url, ms: started.elapsed().as_millis() })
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

// ---------------------------------------------------------------- 封面：文案包 + 生图

/// 封面文案包（由文案模型产出，再交给生图模型/ffmpeg 使用）
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CoverCopy {
    /// 内容类型：影视 / 历史 / 生活 / 科普 / 情感 / 悬疑 / 搞笑 / 其他
    #[serde(default)]
    pub genre: String,
    /// 主标题：≤10 字，必须是最能勾住人的那一句
    #[serde(default)]
    pub title: String,
    /// 副标题：≤16 字，交代冲突/反差，不重复主标题
    #[serde(default)]
    pub sub: String,
    /// 画面主体：谁、在哪、在做什么，给生图模型看
    #[serde(default)]
    pub visual: String,
    /// 色调氛围：如「冷蓝夜色 + 暖橙火光」
    #[serde(default)]
    pub palette: String,
}

/// 让文案模型输出封面文案包（严格 JSON）；解析失败时从文本里抠出第一个 JSON 对象
pub async fn cover_copy(o: &ChatOpts) -> Result<CoverCopy> {
    let txt = chat(o).await?;
    let s = txt.trim();
    let json_str = match (s.find('{'), s.rfind('}')) {
        (Some(a), Some(b)) if b > a => &s[a..=b],
        _ => s,
    };
    let mut c: CoverCopy = serde_json::from_str(json_str).unwrap_or_default();
    c.title = c.title.trim().trim_matches('「').trim_matches('」').trim().to_string();
    c.sub = c.sub.trim().trim_matches('「').trim_matches('」').trim().to_string();
    c.visual = c.visual.trim().to_string();
    c.palette = c.palette.trim().to_string();
    c.genre = c.genre.trim().to_string();
    if c.title.is_empty() {
        let brief: String = txt.chars().take(120).collect();
        bail!("封面文案为空或不是 JSON：{brief}");
    }
    Ok(c)
}

#[derive(Debug, Clone, Default)]
pub struct ImageOpts {
    pub base: String,
    pub key: String,
    pub model: String,
    pub prompt: String,
    /// 1080x1920 / 1920x1080 / 1024x1024
    pub size: String,
    /// 图生图参考（data:image/jpeg;base64,...）；上游不认 image 字段时自动降级为纯文生图
    pub ref_data_url: Option<String>,
}

pub struct ImageOut {
    pub bytes: Vec<u8>,
    pub url: String,
    pub ms: u128,
}

fn images_url(base: &str) -> String {
    let mut b = norm(base);
    if let Some(i) = b.find("/chat/completions") {
        b.truncate(i);
    }
    if b.ends_with("/images/generations") {
        return b;
    }
    format!("{b}/images/generations")
}

/// 把本地图片编码成 data URL，供图生图参考（不依赖额外 crate）
pub fn data_url_jpeg(bytes: &[u8]) -> String {
    format!("data:image/jpeg;base64,{}", b64_encode(bytes))
}

fn b64_encode(src: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((src.len() + 2) / 3 * 4);
    for chunk in src.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

/// OpenAI 兼容 /images/generations；返回图片原始字节
pub async fn gen_image(o: &ImageOpts) -> Result<ImageOut> {
    if o.base.trim().is_empty() || o.key.trim().is_empty() {
        bail!("未配置图像模型：接口地址或 API Key 为空");
    }
    if o.model.trim().is_empty() {
        bail!("未配置图像模型名（如 doubao-seedream-5-5-261028 / gpt-image-2）");
    }
    let url = images_url(&o.base);
    let c = client(300)?;
    let started = std::time::Instant::now();
    let mut last_err = String::new();

    // 先带参考图；上游 400/422 拒绝 image 字段时去掉再试一次（降级为纯文生图）
    for with_ref in [true, false] {
        if with_ref && o.ref_data_url.is_none() {
            continue;
        }
        let mut body = serde_json::json!({
            "model": o.model,
            "prompt": o.prompt,
            "size": o.size,
            "n": 1,
            "response_format": "url",
        });
        if with_ref {
            body["image"] = serde_json::json!(o.ref_data_url.as_deref().unwrap_or(""));
        }
        let resp = match c.post(&url).bearer_auth(&o.key).json(&body).send().await {
            Ok(r) => r,
            Err(e) => {
                last_err = format!("请求 {url} 失败（{e}）");
                continue;
            }
        };
        let code = resp.status().as_u16();
        let text = resp.text().await.unwrap_or_default();
        if !(200..300).contains(&code) {
            last_err = explain(code, &text);
            if with_ref && (code == 400 || code == 422) {
                continue;
            }
            bail!("{last_err}");
        }
        let v: serde_json::Value = serde_json::from_str(&text).context("图像接口返回不是 JSON")?;
        let d = v.pointer("/data/0").cloned().unwrap_or_default();
        if let Some(u) = d.get("url").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
            let img = c
                .get(u)
                .send()
                .await
                .with_context(|| format!("下载生成图失败 {u}"))?;
            if !img.status().is_success() {
                bail!("下载生成图失败：HTTP {}", img.status());
            }
            let bytes = img.bytes().await.context("读取生成图字节失败")?.to_vec();
            if bytes.len() < 1024 {
                bail!("生成图异常（{} 字节）", bytes.len());
            }
            return Ok(ImageOut { bytes, url: u.to_string(), ms: started.elapsed().as_millis() });
        }
        if let Some(b) = d.get("b64_json").and_then(|x| x.as_str()) {
            let bytes = b64_decode(b)?;
            if bytes.len() < 1024 {
                bail!("生成图异常（{} 字节）", bytes.len());
            }
            return Ok(ImageOut { bytes, url: String::new(), ms: started.elapsed().as_millis() });
        }
        last_err = "图像接口没有返回图片（data 为空）".to_string();
    }
    bail!("{last_err}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_url_shapes() {
        assert_eq!(
            images_url("https://api.openlux.ai/v1"),
            "https://api.openlux.ai/v1/images/generations"
        );
        assert_eq!(
            images_url("https://api.openlux.ai/v1/"),
            "https://api.openlux.ai/v1/images/generations"
        );
        assert_eq!(
            images_url("https://api.openlux.ai/v1/chat/completions"),
            "https://api.openlux.ai/v1/images/generations"
        );
    }

    #[test]
    fn b64_roundtrip() {
        let src = b"hello world! \xe4\xbd\xa0\xe5\xa5\xbd".to_vec();
        let e = b64_encode(&src);
        assert_eq!(b64_decode(&e).unwrap(), src);
        assert_eq!(b64_encode(b"a"), "YQ==");
        assert_eq!(b64_encode(b"ab"), "YWI=");
    }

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

    #[test]
    fn chat_url_shapes() {
        assert_eq!(chat_url("https://api.openlux.ai/v1"), "https://api.openlux.ai/v1/chat/completions");
        assert_eq!(chat_url("https://api.openlux.ai/v1/"), "https://api.openlux.ai/v1/chat/completions");
        assert_eq!(
            chat_url("https://api.openlux.ai/v1/chat/completions"),
            "https://api.openlux.ai/v1/chat/completions"
        );
        assert_eq!(chat_url_fallback("https://api.openlux.ai/v1"), None);
        assert_eq!(
            chat_url_fallback("https://api.openlux.ai").as_deref(),
            Some("https://api.openlux.ai/v1/chat/completions")
        );
    }

    #[test]
    fn content_accepts_string_and_array() {
        let s = serde_json::json!("你好");
        assert_eq!(content_text(&s), "你好");
        let arr = serde_json::json!([
            {"type": "text", "text": "第一段"},
            {"type": "text", "text": "第二段"}
        ]);
        assert_eq!(content_text(&arr), "第一段第二段");
        let mixed = serde_json::json!([
            {"type": "reasoning", "text": "思考"},
            {"type": "text", "text": "答案"}
        ]);
        assert_eq!(content_text(&mixed), "答案");
        assert_eq!(content_text(&serde_json::Value::Null), "");
    }
}
