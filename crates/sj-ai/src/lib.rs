//! sj-ai —— 三个 AI 通道的客户端：字幕识别（:6020）、配音合成（:6010）、文案改写（OpenAI 兼容）。

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::Duration;

mod catalog_vendors;
mod clone_voices;
mod hash;
mod local_svc;
mod vendors;

pub use catalog_vendors::{aliyun_voice_catalog, tencent_voice_catalog, tencent_voice_meta};
pub use clone_voices::{clone_voices, find_clone_voice, scan_clone_dir, CloneVoice};
pub use hash::{hmac_sha1, hmac_sha256, sha1, sha256};
pub use local_svc::{ensure_local_clone, health_ok};
pub use vendors::{aliyun_token, aliyun_tts, cloud_clone_tts, tencent_tts, AliyunTts, CloudCloneTts, TencentTts};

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
    /// 火山 2.0 的 `X-Api-Key`（原版 `Config/huoshan.txt` 的 `ApiKey`）。填了就走 v3 单向流式
    pub api_key: String,
    /// 原版 `huoshan_U_id`（v3 请求体的 `user.uid`）
    pub uid: String,
    pub voice_type: String,
    pub speed: f32,
    pub pitch: f32,
    pub volume: f32,
    /// wav | mp3
    pub encoding: String,
}

impl VolcanoTts {
    /// 是否走 2.0 单向流式（原版 `CreateMp3V2`）：有 ApiKey 就走，否则退回 1.0 的 Bearer 老接口
    fn use_v3(&self) -> bool {
        !self.api_key.trim().is_empty()
    }

    /// 原版 `DuanJuJieshuo.DubOneItemAsync` 的换算：倍率 → ±100 / ±12 整数
    fn v3_rates(&self) -> (i32, i32, i32) {
        let sp = (((self.speed - 1.0) * 100.0).round() as i32).clamp(-50, 100);
        let ld = (((self.volume - 1.0) * 100.0).round() as i32).clamp(-50, 100);
        let pi = (((self.pitch - 1.0) * 12.0).round() as i32).clamp(-12, 12);
        (sp, ld, pi)
    }
}

/// 调用火山引擎语音合成，返回音频字节（按凭据自动选 2.0 单向流式 / 1.0 老接口）
pub async fn volcano_tts(p: &VolcanoTts, text: &str) -> Result<Vec<u8>> {
    if text.trim().is_empty() {
        bail!("配音文本为空");
    }
    if p.use_v3() {
        return volcano_tts_v3(p, text).await;
    }
    if p.app_id.trim().is_empty() || p.token.trim().is_empty() {
        bail!("火山配音未配置：请填「火山 APIKey」（豆包语音 2.0），或旧的 appid + token");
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

/// 火山豆包语音 2.0 单向流式（原版 `Huoshan.CreateMp3V2` → `CreateMp3Unidirectional`）。
///
/// 与 1.0 老接口的区别是硬差异：2.0 的音色（`*_uranus_bigtts`）只在这条通道上有，
/// 参数也换成了 `speaker` + `speech_rate/loudness_rate` 整数百分比 + `additions.post_process.pitch`，
/// 返回是 SSE 行里逐片 base64，要按行拼起来再解一次。
pub async fn volcano_tts_v3(p: &VolcanoTts, text: &str) -> Result<Vec<u8>> {
    let (speech_rate, loudness_rate, pitch) = p.v3_rates();
    let uid = if p.uid.trim().is_empty() { p.app_id.trim() } else { p.uid.trim() };
    let additions = serde_json::json!({
        "post_process": { "pitch": pitch },
        "silence_duration": 0
    })
    .to_string();
    let body = serde_json::json!({
        "user": { "uid": uid },
        "req_params": {
            "text": text,
            "speaker": p.voice_type,
            "audio_params": {
                "format": "mp3",
                "sample_rate": 24000,
                "speech_rate": speech_rate,
                "loudness_rate": loudness_rate,
            },
            "additions": additions,
        }
    });
    let req_id = format!(
        "{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}",
        std::process::id(),
        text.len() & 0xffff,
        (text.len() * 7) & 0xfff,
        (std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_millis())
            .unwrap_or(0)
            & 0xffff) as u16,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
            & 0xffff_ffff_ffff
    );
    let c = client(180)?;
    let r = c
        .post("https://openspeech.bytedance.com/api/v3/tts/unidirectional")
        .header("X-Api-Key", p.api_key.trim())
        .header("X-Api-Resource-Id", "seed-tts-2.0")
        .header("X-Api-Request-Id", req_id)
        .json(&body)
        .send()
        .await
        .context("请求火山配音 2.0 失败")?;
    let status = r.status();
    let resp = r.text().await.context("读取火山配音 2.0 返回失败")?;
    if !status.is_success() {
        bail!("火山配音 2.0 请求失败({status}): {}", err_snippet(&resp));
    }
    let mut acc = String::new();
    for line in resp.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(':') {
            continue;
        }
        let json = line.strip_prefix("data:").map(str::trim).unwrap_or(line);
        let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else {
            continue;
        };
        let (code, msg) = match v.get("header") {
            Some(h) => (
                h.get("code").and_then(|x| x.as_i64()).unwrap_or(0),
                h.get("message").and_then(|x| x.as_str()).unwrap_or("").to_string(),
            ),
            None => (
                v.get("code").and_then(|x| x.as_i64()).unwrap_or(0),
                v.get("message")
                    .or_else(|| v.get("msg"))
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string(),
            ),
        };
        if code != 0 && code != 20_000_000 {
            bail!("火山配音 2.0 合成失败(code={code}): {msg}");
        }
        if let Some(d) = v.get("data").and_then(|x| x.as_str()) {
            if !d.is_empty() {
                acc.push_str(d);
            }
        }
    }
    if acc.is_empty() {
        bail!("火山配音 2.0 未返回音频数据: {}", err_snippet(&resp));
    }
    let bytes = b64_decode(&acc)?;
    if bytes.len() < 100 {
        bail!("火山配音 2.0 返回音频过短（{} 字节）", bytes.len());
    }
    Ok(bytes)
}

/// 从上游错误响应里抓一句人话（原版 `ExtractErrorMessage`）
fn err_snippet(resp: &str) -> String {
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(resp.trim()) {
        if let Some(m) = v
            .get("header")
            .and_then(|h| h.get("message"))
            .and_then(|x| x.as_str())
        {
            return m.to_string();
        }
        if let Some(m) = v
            .get("message")
            .or_else(|| v.get("msg"))
            .and_then(|x| x.as_str())
        {
            return m.to_string();
        }
    }
    resp.chars().take(200).collect()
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

// ---------------------------------------------------------------- 微软在线配音（Edge Read Aloud）
//
// 走 Edge 浏览器的「大声朗读」在线接口：无需 Key、无需订阅，输出 mp3。
// 协议要点：
//   * 连接参数带 Sec-MS-GEC（按 5 分钟取整的 Windows 文件时间 + 固定 token 做 SHA256）
//   * 先发 speech.config（声明 mp3 输出格式），再发 ssml
//   * 二进制帧 = 2 字节大端头长度 + 头文本 + 音频数据；头含 Path:audio 才是音频
//   * 收到文本帧含 Path:turn.end 表示合成结束

/// 微软 Edge 朗读接口的固定 TrustedClientToken（公开常量）
const EDGE_TOKEN: &str = "6A5AA1D4EAFF4E9FB37E23D68491D6F4";
/// Edge 版本号（Sec-MS-GEC 签名版本需与之对应；微软升级时同步改这里）
const EDGE_FULL_VER: &str = "143.0.3650.75";
const EDGE_GEC_VERSION: &str = "2-143.0.3650.75";

#[derive(Debug, Clone)]
pub struct EdgeTts {
    /// 音色短名，如 zh-CN-YunxiNeural
    pub voice: String,
    /// 1.0 = 原速
    pub rate: f32,
    /// 1.0 = 原调
    pub pitch: f32,
    /// 1.0 = 原音量
    pub volume: f32,
}

impl Default for EdgeTts {
    fn default() -> Self {
        Self { voice: "zh-CN-YunxiNeural".into(), rate: 1.0, pitch: 1.0, volume: 1.0 }
    }
}

fn rol16(v: u32) -> u32 {
    v.rotate_left(16)
}

fn hex_upper(b: &[u8]) -> String {
    b.iter().map(|x| format!("{:02X}", x)).collect()
}

/// 按小端 32 位字切分，不足补零；字数为奇数时再补一个 0（对齐 CS64 的双字配对）
fn words_le4_even(data: &[u8]) -> Vec<u32> {
    let mut d = data.to_vec();
    while d.len() % 4 != 0 {
        d.push(0);
    }
    let mut w: Vec<u32> = d.chunks(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
    if w.len() % 2 == 1 {
        w.push(0);
    }
    w
}

// ---- 微软私有改造版 SHA256（v2 签名专用，非标准 SHA256，逐行移植自官方实现）----
const SHA_INITIAL: [u32; 8] = [
    0x6A09E667, 0xBB67AE85, 0x3C6EF372, 0xA54FF53A, 0x510E527F, 0x9B05688C, 0x1F83D9AB, 0x5BE0CD19,
];
const SHA_STATE: [u32; 8] = [
    0xFD9FBEA2, 0x91243CE7, 0xBE499094, 0xCD2E1E0A, 0x6C006F49, 0x04BD35AB, 0xFEB0A7E4, 0x03EFFBD2,
];
const SHA_SCHEDULE: [u32; 14] = [
    0xEB24BF9E, 0x1558691F, 0xA0C09EE2, 0x0CFA32BA, 0xA622EE8C, 0xD1DD9491, 0xC0DD25A0, 0xF9E70AB6,
    0xF0C31573, 0x7058CE4E, 0x7188E606, 0x00E5AB33, 0xD258B060, 0x72766564,
];
const SHA_ROUND: [u32; 64] = [
    0x428A2F98, 0x71374491, 0xB5C0FBCF, 0xE9B5DBA5, 0x3956C25B, 0x59F111F1, 0x923F82A4, 0xAB1C5ED5,
    0xD807AA98, 0x12835B01, 0x243185BE, 0x550C7DC3, 0x72BE5D74, 0x80DEB1FE, 0x9BDC06A7, 0xC19BF174,
    0xE49B69C1, 0xEFBE4786, 0x0FC19DC6, 0x240CA1CC, 0x2DE92C6F, 0x4A7484AA, 0x5CB0A9DC, 0x76F988DA,
    0x983E5152, 0xA831C66D, 0xB00327C8, 0xBF597FC7, 0xC6E00BF3, 0xD5A79147, 0x06CA6351, 0x14292967,
    0x27B70A85, 0x2E1B2138, 0x4D2C6DFC, 0x53380D13, 0x650A7354, 0x766A0ABB, 0x81C2C92E, 0x92722C85,
    0xA2BFE8A1, 0xA81A664B, 0xC24B8B70, 0xC76C51A3, 0xD192E819, 0xD6990624, 0xF40E3585, 0x106AA070,
    0x19A4C116, 0x1E376C08, 0x2748774C, 0x34B0BCB5, 0x391C0CB3, 0x4ED8AA4A, 0x5B9CCA4F, 0x682E6FF3,
    0x748F82EE, 0x78A5636F, 0x84C87814, 0x8CC70208, 0x90BEFFFA, 0xA4506CEB, 0xBEF9A3F7, 0xC67178F2,
];
const SHA_ADJUSTMENT: u32 = 0xC9DC_06A7;
const SHA_SIGMA0_ADJ: u32 = 0x059C_0B80;
const SHA_SIGMA1_ADJ: u32 = 0x000B_92C0;

fn sigma0(v: u32) -> u32 {
    (v >> 7) ^ (v << 25) ^ (v >> 18) ^ (v << 14) ^ (v >> 3)
}
fn sigma1(v: u32) -> u32 {
    (v >> 17) ^ (v << 15) ^ (v >> 19) ^ (v << 13) ^ (v >> 10)
}
fn big_sigma0(v: u32) -> u32 {
    v.rotate_right(2) ^ v.rotate_right(13) ^ v.rotate_right(22)
}
fn big_sigma1(v: u32) -> u32 {
    v.rotate_right(6) ^ v.rotate_right(11) ^ v.rotate_right(25)
}

fn sha_rounds(mut s: [u32; 8], words: &[u32], first_round: usize) -> [u32; 8] {
    // 只有「从第 14 轮起跑」的分支才使用被改写过的常量表（与官方实现一致）
    let mut k = SHA_ROUND;
    if first_round == 14 {
        k[14] = SHA_ADJUSTMENT;
    }
    for i in first_round..64 {
        let (a, b, c, d, e, f, g, h) =
            (s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]);
        let ch = (e & f) ^ ((!e) & g);
        let t1 = h
            .wrapping_add(big_sigma1(e))
            .wrapping_add(ch)
            .wrapping_add(k[i])
            .wrapping_add(words[i]);
        let maj = (a & b) | (c & (a | b));
        let t2 = big_sigma0(a).wrapping_add(maj);
        s = [t1.wrapping_add(t2), a, b, c, d.wrapping_add(t1), e, f, g];
    }
    s
}

fn sha_expand(words: &mut Vec<u32>, from: usize) {
    for i in from..64 {
        let v = sigma1(words[i - 2])
            .wrapping_add(words[i - 7])
            .wrapping_add(sigma0(words[i - 15]))
            .wrapping_add(words[i - 16]);
        words.push(v);
    }
}

fn sha_init(salt: &[u8]) -> [u32; 8] {
    let mut words = vec![0u32; 16];
    words[14] = ((salt[0] as u32) << 16) | ((salt[1] as u32) << 8) | salt[2] as u32;
    words[15] = u32::from_be_bytes([salt[3], salt[4], salt[5], salt[6]]);
    for i in 16..30 {
        let mut v = SHA_SCHEDULE[i - 16];
        v = v.wrapping_add(if i == 16 {
            sigma1(words[i - 2]) ^ SHA_SIGMA1_ADJ
        } else {
            sigma1(words[i - 2])
        });
        if i >= 21 {
            v = v.wrapping_add(words[i - 7]);
        }
        if i >= 29 {
            v = v.wrapping_add(if i == 29 {
                sigma0(words[i - 15]) ^ SHA_SIGMA0_ADJ
            } else {
                sigma0(words[i - 15])
            });
        }
        words.push(v);
    }
    words.push(
        sigma1(words[28])
            .wrapping_add(words[23])
            .wrapping_add(sigma0(words[15]))
            .wrapping_add(words[14])
            .wrapping_add(SHA_ADJUSTMENT)
            .wrapping_sub(SHA_ROUND[14]),
    );
    sha_expand(&mut words, 31);
    let working = sha_rounds(SHA_STATE, &words, 14);
    let mut out = [0u32; 8];
    for i in 0..8 {
        out[i] = SHA_INITIAL[i].wrapping_add(working[i]);
    }
    out
}

/// 微软私有 SHA256：返回 32 字节摘要
fn sha_digest(data: &[u8]) -> Vec<u8> {
    let length = 57 + data.len();
    let mut padded = data[7..].to_vec();
    padded.push(0x80);
    let zeros = (55i64 - length as i64).rem_euclid(64) as usize;
    padded.extend(std::iter::repeat_n(0u8, zeros));
    padded.extend_from_slice(&((length as u64) * 8).to_be_bytes());

    let mut state = sha_init(&data[..7]);
    for block in padded.chunks(64) {
        let mut words: Vec<u32> = (0..16)
            .map(|i| u32::from_be_bytes([block[i * 4], block[i * 4 + 1], block[i * 4 + 2], block[i * 4 + 3]]))
            .collect();
        sha_expand(&mut words, 16);
        let working = sha_rounds(state, &words, 0);
        for i in 0..8 {
            state[i] = state[i].wrapping_add(working[i]);
        }
    }
    state.iter().flat_map(|w| w.to_be_bytes()).collect()
}

const CS64_FACTOR: u32 = 0x8289_3933;const CS64_ADJ0: u32 = 0xF2F9_0B1A;
const CS64_ADJ1: u32 = 0x0B1A_0000;
/// (系数, 偏移) 对，微软 Edge 签名私有常量
const CS64_COEF: [(u32, u32); 14] = [
    (0xE82E91B1, 0xB32700D0),
    (0x44DE24C6, 0x88DFF51D),
    (0x3BEB65BC, 0x29514038),
    (0xC89C5933, 0xB328CBDF),
    (0x8D1EC211, 0xD405B4D5),
    (0x314EF5D5, 0x26E55F3C),
    (0xE92491B1, 0x607801C6),
    (0xF0A5B9D5, 0x82B2C1FB),
    (0x06064CF3, 0xFA51A3DA),
    (0xDA79FA60, 0x207CC464),
    (0xBED20560, 0x3C3C74F3),
    (0x89F9C9F8, 0xD2D14B61),
    (0x35FA38C6, 0xBB04A2C1),
    (0xCB49E3C6, 0xC5626167),
];

/// CS64 摘要：微软 v2 签名的第一段（16 个十六进制字符）
fn cs64_digest(data: &[u8], digest: &[u8]) -> (u32, u32) {
    let key_a = u32::from_le_bytes([digest[0], digest[1], digest[2], digest[3]]) | 1;
    let key_b = u32::from_le_bytes([digest[4], digest[5], digest[6], digest[7]]) | 1;
    let factors = [key_a.wrapping_mul(CS64_FACTOR), key_b.wrapping_mul(CS64_FACTOR)];

    let mut terms: Vec<u32> =
        CS64_COEF.iter().enumerate().map(|(i, c)| c.0.wrapping_mul(factors[i % 2])).collect();
    let mut offsets: Vec<u32> = CS64_COEF.iter().map(|c| c.1).collect();

    let mut buf = vec![0u8];
    buf.extend_from_slice(data);
    for (index, w) in words_le4_even(&buf).into_iter().enumerate() {
        let even = index % 2 == 0;
        let mut term = w.wrapping_mul(if even { key_a } else { key_b });
        let mut off = rol16(w).wrapping_mul(if even { 0xEF05_69FB } else { 0xC317_13DB });
        if index == 0 {
            term = term.wrapping_add(CS64_ADJ0.wrapping_mul(factors[0]));
            off = off.wrapping_add(CS64_ADJ1);
        }
        terms.push(term);
        offsets.push(off);
    }

    let (mut swap_acc, mut swap_last, mut state, mut acc) = (0u32, 0u32, 0u32, 0u32);
    let mut i = 0;
    while i + 1 < terms.len() {
        let (x, y) = (terms[i], terms[i + 1]);
        let t = rol16(offsets[i].wrapping_add(x));
        let q = t.wrapping_mul(0x76F5_0F34);
        swap_acc = swap_acc.wrapping_add(rol16(q).wrapping_mul(0xC3EF_EA97).wrapping_add(q));
        let t = rol16(offsets[i + 1].wrapping_add(y));
        let q = t.wrapping_mul(0x1881_CE3C);
        swap_last = rol16(q).wrapping_mul(0x35BD_1EC9).wrapping_add(q);
        swap_acc = swap_acc.wrapping_add(swap_last);

        state = state.wrapping_mul(key_a).wrapping_add(x);
        state = rol16(state).wrapping_mul(0xCF98_B111);
        state = rol16(state).wrapping_mul(0x8708_5B9F);
        state = rol16(state).wrapping_mul(0x12CE_B96D);
        state = rol16(state).wrapping_mul(0x257E_1D83);
        acc = acc.wrapping_add(state);
        let mut t = state.wrapping_mul(key_b).wrapping_add(y);
        t = rol16(t).wrapping_mul(0xA274_16F5);
        t = rol16(t).wrapping_mul(0xD383_96FF);
        state = rol16(rol16(t).wrapping_mul(0x7C93_2B89)).wrapping_mul(0xBFA4_9F69);
        acc = acc.wrapping_add(state);
        i += 2;
    }
    (swap_last ^ state, swap_acc ^ acc)
}

/// Sec-MS-GEC v2 签名：`<CS64 8字节小端 16位hex>-<SHA256 64位hex>`，全部大写
pub fn sec_ms_gec() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);
    sec_ms_gec_at(now)
}

/// 指定 unix 时间戳（秒）的签名，用于与官方实现逐位比对
pub fn sec_ms_gec_at(unix_ts: f64) -> String {
    // Windows 文件时间：1970 → 1601 相差 11644473600 秒；单位 100ns（×1e7）；按 300 秒对齐
    let mut ticks = unix_ts + 11_644_473_600.0;
    ticks -= ticks % 300.0;
    ticks *= 1e7;
    let s = format!("{:.0}{}", ticks, EDGE_TOKEN);

    let digest = sha_digest(s.as_bytes());
    let (w0, w1) = cs64_digest(s.as_bytes(), &digest);
    let mut cs = [0u8; 8];
    cs[0..4].copy_from_slice(&w0.to_le_bytes());
    cs[4..8].copy_from_slice(&w1.to_le_bytes());
    format!("{}-{}", hex_upper(&cs), hex_upper(&digest))
}

/// 32 位小写十六进制随机串（用于 ConnectionId / RequestId，不引入 rand 依赖）
fn rand_hex() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed) as u128;
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mix = t ^ (n.wrapping_mul(0x9E37_79B9_7F4A_7C15)) ^ ((std::process::id() as u128) << 64);
    format!("{:032x}", mix)
}

fn edge_pct(v: f32) -> String {
    let d = (v - 1.0) * 100.0;
    if d >= 0.0 { format!("+{}%", d.round() as i32) } else { format!("-{}%", (-d).round() as i32) }
}

fn edge_hz(v: f32) -> String {
    let d = (v - 1.0) * 50.0;
    if d >= 0.0 { format!("+{}Hz", d.round() as i32) } else { format!("-{}Hz", (-d).round() as i32) }
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
}

/// 合成一段文本，返回 mp3 字节（幂等重试：微软侧偶发断连/签名窗口切换，失败自动重连，最多 3 次）
pub async fn edge_tts(p: &EdgeTts, text: &str) -> Result<Vec<u8>> {
    let mut last: Option<anyhow::Error> = None;
    for attempt in 0..3 {
        match edge_tts_once(p, text).await {
            Ok(b) => return Ok(b),
            Err(e) => {
                if attempt < 2 {
                    tokio::time::sleep(Duration::from_millis(400 + attempt as u64 * 700)).await;
                }
                last = Some(e);
            }
        }
    }
    Err(last.unwrap_or_else(|| anyhow::anyhow!("微软配音失败"))).context("微软配音连续 3 次失败")
}

async fn edge_tts_once(p: &EdgeTts, text: &str) -> Result<Vec<u8>> {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    use tokio_tungstenite::tungstenite::Message;

    let text = text.trim();
    if text.is_empty() {
        bail!("配音文本为空");
    }
    let voice = if p.voice.trim().is_empty() { "zh-CN-YunxiNeural" } else { p.voice.trim() };
    if !voice.to_ascii_lowercase().contains("neural") {
        bail!("微软配音音色名不合法（应形如 zh-CN-YunxiNeural）：{voice}");
    }

    let gec = sec_ms_gec();
    let url = format!(
        "wss://speech.platform.bing.com/consumer/speech/synthesize/readaloud/edge/v1?TrustedClientToken={EDGE_TOKEN}&ConnectionId={}&Sec-MS-GEC={gec}&Sec-MS-GEC-Version={EDGE_GEC_VERSION}",
        rand_hex()
    );
    let mut req = url.into_client_request().context("构造微软配音连接失败")?;
    {
        let h = req.headers_mut();
        let hv = |s: &str| tokio_tungstenite::tungstenite::http::HeaderValue::from_str(s).unwrap();
        let major = EDGE_FULL_VER.split('.').next().unwrap_or("143");
        h.insert("Origin", hv("chrome-extension://jdiccldimpdaibmpdkjnbmckianbfold"));
        h.insert(
            "User-Agent",
            hv(&format!(
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{major}.0.0.0 Safari/537.36 Edg/{major}.0.0.0"
            )),
        );
        h.insert("Accept-Encoding", hv("gzip, deflate, br, zstd"));
        h.insert("Accept-Language", hv("en-US,en;q=0.9"));
        h.insert("Pragma", hv("no-cache"));
        h.insert("Cache-Control", hv("no-cache"));
        h.insert("Cookie", hv(&format!("muid={};", rand_hex().to_uppercase())));
    }

    let (mut ws, _resp) = tokio::time::timeout(Duration::from_secs(20), tokio_tungstenite::connect_async(req))
        .await
        .context("连接微软配音服务超时（检查网络/代理）")?
        .context("连接微软配音服务失败（可能需要代理）")?;

    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let config = format!(
        "X-Timestamp:{ts}\r\nContent-Type:application/json; charset=utf-8\r\nPath:speech.config\r\n\r\n\
{{\"context\":{{\"synthesis\":{{\"audio\":{{\"metadataoptions\":{{\"sentenceBoundaryEnabled\":\"false\",\"wordBoundaryEnabled\":\"false\"}},\"outputFormat\":\"audio-24khz-48kbitrate-mono-mp3\"}}}}}}}}"
    );
    ws.send(Message::Text(config.into())).await.context("发送微软配音配置失败")?;

    let ssml = format!(
        "X-RequestId:{}\r\nContent-Type:application/ssml+xml\r\nX-Timestamp:{ts}Z\r\nPath:ssml\r\n\r\n\
<speak version='1.0' xmlns='http://www.w3.org/2001/10/synthesis' xml:lang='zh-CN'>\
<voice name='{voice}'><prosody pitch='{}' rate='{}' volume='{}'>{}</prosody></voice></speak>",
        rand_hex(),
        edge_hz(p.pitch),
        edge_pct(p.rate),
        edge_pct(p.volume),
        xml_escape(text)
    );
    ws.send(Message::Text(ssml.into())).await.context("发送微软配音请求失败")?;

    let mut audio: Vec<u8> = Vec::new();
    let started = std::time::Instant::now();
    loop {
        if started.elapsed() > Duration::from_secs(180) {
            bail!("微软配音超时（180 秒未返回完整音频），已收到 {} 字节", audio.len());
        }
        let next = tokio::time::timeout(Duration::from_secs(60), ws.next()).await;
        let msg = match next {
            Ok(Some(m)) => m.context("读取微软配音数据失败")?,
            Ok(None) => break,
            Err(_) => {
                if audio.is_empty() {
                    bail!("微软配音无响应（60 秒内没有数据）");
                }
                break;
            }
        };
        match msg {
            Message::Binary(b) => {
                if b.len() < 2 {
                    continue;
                }
                let hlen = u16::from_be_bytes([b[0], b[1]]) as usize;
                if b.len() < 2 + hlen {
                    continue;
                }
                let header = String::from_utf8_lossy(&b[2..2 + hlen]);
                if header.contains("Path:audio") {
                    audio.extend_from_slice(&b[2 + hlen..]);
                }
            }
            Message::Text(t) => {
                if t.as_str().contains("Path:turn.end") {
                    break;
                }
            }
            Message::Close(_) => break,
            _ => {}
        }
    }
    let _ = ws.close(None).await;

    if audio.is_empty() {
        bail!("微软配音没有返回音频（音色名是否有效？试 zh-CN-YunxiNeural）");
    }
    if audio.len() < 1024 {
        bail!("微软配音返回音频过短（{} 字节）", audio.len());
    }
    Ok(audio)
}

/// 词级时间戳（微软返回的音视频元数据，单位 100 纳秒）
#[derive(Debug, Clone)]
pub struct WordBoundary {
    pub text: String,
    /// 起始偏移（100ns）
    pub offset: u64,
    /// 持续时长（100ns）
    pub duration: u64,
}

impl WordBoundary {
    pub fn start_sec(&self) -> f64 {
        self.offset as f64 / 1e7
    }
    pub fn end_sec(&self) -> f64 {
        (self.offset + self.duration) as f64 / 1e7
    }
}

/// 合成一段文本，同时返回词级时间戳（打开 wordBoundaryEnabled）。
///
/// 与 `edge_tts` 的唯一差别：请求 head 里 `wordBoundaryEnabled` 为 true，
/// 服务端会在音频之间插入 `Path:audio.metadata` 文本帧，含每个词的 offset/duration。
/// 音频字节与 `edge_tts` 完全一致（同一 outputFormat），因此可用于「整段合成 + 事后按元数据对齐字幕」。
pub async fn edge_tts_meta(p: &EdgeTts, text: &str) -> Result<(Vec<u8>, Vec<WordBoundary>)> {
    edge_tts_meta_ssml(p, &xml_escape(text)).await
}

/// 与 `edge_tts_meta` 相同，但 `body` 视为「已转义、可直接放进 `<prosody>` 的内容」。
///
/// 需要往 SSML 里插原生标签（如句间 `<break time="200ms"/>`）时必须走这个入口：
/// 走 `edge_tts_meta` 的话，标签会被 `xml_escape` 转义成普通文字，服务端会把
/// `<break time="200ms"/>` 当文本念出来，每处白烧 0.7~0.8 秒语音，
/// 时长凭空膨胀约 25%，听感也变成一串怪音。
pub async fn edge_tts_meta_ssml(p: &EdgeTts, body: &str) -> Result<(Vec<u8>, Vec<WordBoundary>)> {
    let mut last: Option<anyhow::Error> = None;
    for attempt in 0..3 {
        match edge_tts_meta_once(p, body).await {
            Ok(v) => return Ok(v),
            Err(e) => {
                if attempt < 2 {
                    tokio::time::sleep(Duration::from_millis(400 + attempt as u64 * 700)).await;
                }
                last = Some(e);
            }
        }
    }
    Err(last.unwrap_or_else(|| anyhow::anyhow!("微软配音失败"))).context("微软配音连续 3 次失败")
}

async fn edge_tts_meta_once(p: &EdgeTts, text: &str) -> Result<(Vec<u8>, Vec<WordBoundary>)> {
    // 注意：入参是「已转义」的 prosody 内文本，允许原生 SSML 标签（<break/>），
    // 这里不能再做 xml_escape，否则标签会被当文字念出来。
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    use tokio_tungstenite::tungstenite::Message;

    let text = text.trim();
    if text.is_empty() {
        bail!("配音文本为空");
    }
    let voice = if p.voice.trim().is_empty() { "zh-CN-YunxiNeural" } else { p.voice.trim() };
    if !voice.to_ascii_lowercase().contains("neural") {
        bail!("微软配音音色名不合法（应形如 zh-CN-YunxiNeural）：{voice}");
    }

    let gec = sec_ms_gec();
    let url = format!(
        "wss://speech.platform.bing.com/consumer/speech/synthesize/readaloud/edge/v1?TrustedClientToken={EDGE_TOKEN}&ConnectionId={}&Sec-MS-GEC={gec}&Sec-MS-GEC-Version={EDGE_GEC_VERSION}",
        rand_hex()
    );
    let mut req = url.into_client_request().context("构造微软配音连接失败")?;
    {
        let h = req.headers_mut();
        let hv = |s: &str| tokio_tungstenite::tungstenite::http::HeaderValue::from_str(s).unwrap();
        let major = EDGE_FULL_VER.split('.').next().unwrap_or("143");
        h.insert("Origin", hv("chrome-extension://jdiccldimpdaibmpdkjnbmckianbfold"));
        h.insert(
            "User-Agent",
            hv(&format!(
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{major}.0.0.0 Safari/537.36 Edg/{major}.0.0.0"
            )),
        );
        h.insert("Accept-Encoding", hv("gzip, deflate, br, zstd"));
        h.insert("Accept-Language", hv("en-US,en;q=0.9"));
        h.insert("Pragma", hv("no-cache"));
        h.insert("Cache-Control", hv("no-cache"));
        h.insert("Cookie", hv(&format!("muid={};", rand_hex().to_uppercase())));
    }

    let (mut ws, _resp) = tokio::time::timeout(Duration::from_secs(20), tokio_tungstenite::connect_async(req))
        .await
        .context("连接微软配音服务超时（检查网络/代理）")?
        .context("连接微软配音服务失败（可能需要代理）")?;

    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    // 与 edge_tts 唯一差别：打开 wordBoundaryEnabled
    let config = format!(
        "X-Timestamp:{ts}\r\nContent-Type:application/json; charset=utf-8\r\nPath:speech.config\r\n\r\n\
{{\"context\":{{\"synthesis\":{{\"audio\":{{\"metadataoptions\":{{\"sentenceBoundaryEnabled\":\"true\",\"wordBoundaryEnabled\":\"true\"}},\"outputFormat\":\"audio-24khz-48kbitrate-mono-mp3\"}}}}}}}}"
    );
    ws.send(Message::Text(config.into())).await.context("发送微软配音配置失败")?;

    let ssml = format!(
        "X-RequestId:{}\r\nContent-Type:application/ssml+xml\r\nX-Timestamp:{ts}Z\r\nPath:ssml\r\n\r\n\
<speak version='1.0' xmlns='http://www.w3.org/2001/10/synthesis' xml:lang='zh-CN'>\
<voice name='{voice}'><prosody pitch='{}' rate='{}' volume='{}'>{}</prosody></voice></speak>",
        rand_hex(),
        edge_hz(p.pitch),
        edge_pct(p.rate),
        edge_pct(p.volume),
        text
    );
    ws.send(Message::Text(ssml.into())).await.context("发送微软配音请求失败")?;

    let mut audio: Vec<u8> = Vec::new();
    let mut wbs: Vec<WordBoundary> = Vec::new();
    // 服务端拒绝 SSML（如含 <break>）时会直接结束连接、不返回任何音频，
    // 把那一帧原文留下来，报错时才看得出到底是 SSML 不合法还是音色名不对。
    let mut srv_msg = String::new();
    let started = std::time::Instant::now();
    loop {
        // 整段合成时音频本身就是分钟级，超时必须远大于音频时长，
        // 否则元数据（词边界）会在音频收完前被掐断，字幕时间轴直接失真。
        if started.elapsed() > Duration::from_secs(1800) {
            bail!("微软配音超时（1800 秒未返回完整音频），已收到 {} 字节", audio.len());
        }
        let next = tokio::time::timeout(Duration::from_secs(180), ws.next()).await;
        let msg = match next {
            Ok(Some(m)) => m.context("读取微软配音数据失败")?,
            Ok(None) => break,
            Err(_) => {
                if audio.is_empty() {
                    bail!("微软配音无响应（120 秒内没有数据）");
                }
                break;
            }
        };
        match msg {
            Message::Binary(b) => {
                if b.len() < 2 {
                    continue;
                }
                let hlen = u16::from_be_bytes([b[0], b[1]]) as usize;
                if b.len() < 2 + hlen {
                    continue;
                }
                let header = String::from_utf8_lossy(&b[2..2 + hlen]);
                if header.contains("Path:audio") {
                    audio.extend_from_slice(&b[2 + hlen..]);
                }
            }
            Message::Text(t) => {
                let s = t.as_str();
                if s.contains("Path:turn.end") {
                    if audio.is_empty() {
                        srv_msg = s.chars().take(400).collect();
                    }
                    break;
                }
                if s.contains("Path:audio.metadata") {
                    if let Some(pos) = s.find("\r\n\r\n") {
                        let body = &s[pos + 4..];
                        if let Ok(v) = serde_json::from_str::<serde_json::Value>(body) {
                            if let Some(arr) = v["Metadata"].as_array() {
                                for item in arr {
                                    if item["Type"].as_str() == Some("WordBoundary") {
                                        let d = &item["Data"];
                                        let w = d["text"]["Text"].as_str().unwrap_or("").to_string();
                                        let o = d["Offset"].as_u64().unwrap_or(0);
                                        let du = d["Duration"].as_u64().unwrap_or(0);
                                        if !w.is_empty() {
                                            wbs.push(WordBoundary { text: w, offset: o, duration: du });
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            Message::Close(_) => break,
            _ => {}
        }
    }
    let _ = ws.close(None).await;

    if audio.is_empty() {
        if !srv_msg.trim().is_empty() {
            let one = srv_msg.replace(['\r', '\n'], " ");
            bail!("微软配音没有返回音频。服务端返回：{}", one.trim());
        }
        bail!("微软配音没有返回音频（音色名是否有效？试 zh-CN-YunxiNeural）");
    }
    if audio.len() < 1024 {
        bail!("微软配音返回音频过短（{} 字节）", audio.len());
    }
    Ok((audio, wbs))
}

/// 微软在线配音的常用中文音色（与原版「配音员」列表同构）
pub fn edge_voice_catalog() -> Vec<VoiceItem> {
    let mk = |n: &str, c: &str, d: &str| VoiceItem { name: n.into(), code: c.into(), desc: d.into() };
    vec![
        mk("云希（男·年轻自然）", "zh-CN-YunxiNeural", "微软 · 普通话 · 适合口播/日常"),
        mk("云健（男·激情解说）", "zh-CN-YunjianNeural", "微软 · 普通话 · 适合影视解说/体育"),
        mk("云扬（男·新闻播报）", "zh-CN-YunyangNeural", "微软 · 普通话 · 沉稳专业"),
        mk("云夏（男·少年）", "zh-CN-YunxiaNeural", "微软 · 普通话 · 少年感"),
        mk("晓晓（女·温柔）", "zh-CN-XiaoxiaoNeural", "微软 · 普通话 · 通用女声"),
        mk("晓伊（女·活泼）", "zh-CN-XiaoyiNeural", "微软 · 普通话 · 年轻活泼"),
        mk("晓北（女·东北）", "zh-CN-liaoning-XiaobeiNeural", "微软 · 东北话 · 接地气"),
        mk("晓妮（女·陕西）", "zh-CN-shaanxi-XiaoniNeural", "微软 · 陕西话 · 方言味道"),
        mk("晓曼（女·粤语）", "zh-HK-HiuMaanNeural", "微软 · 粤语"),
        mk("晓臻（女·台湾）", "zh-TW-HsiaoChenNeural", "微软 · 台湾国语"),
    ]
}

#[cfg(test)]
mod edge_tests {
    use super::*;

    #[test]
    fn gec_is_v2_shape() {
        let g = sec_ms_gec();
        // v2 形如 "<16 hex>-<64 hex>"，全部大写
        let parts: Vec<&str> = g.split('-').collect();
        assert_eq!(parts.len(), 2, "格式不对：{g}");
        assert_eq!(parts[0].len(), 16);
        assert_eq!(parts[1].len(), 64);
        assert!(g.chars().all(|c| c.is_ascii_hexdigit() || c == '-'));
        assert!(g.chars().all(|c| !c.is_ascii_lowercase()));
    }

    #[test]
    fn gec_aligned_to_5min() {
        // 同一 5 分钟窗口内必须稳定，否则微软会 403
        assert_eq!(sec_ms_gec(), sec_ms_gec());
    }

    #[test]
    fn rate_pitch_strings() {
        assert_eq!(edge_pct(1.0), "+0%");
        assert_eq!(edge_pct(1.2), "+20%");
        assert_eq!(edge_pct(0.9), "-10%");
        assert_eq!(edge_hz(1.0), "+0Hz");
        assert_eq!(edge_hz(0.8), "-10Hz");
    }

    #[test]
    fn id_is_32_hex_and_unique() {
        let a = rand_hex();
        let b = rand_hex();
        assert_eq!(a.len(), 32);
        assert_ne!(a, b);
    }

    #[test]
    fn gec_matches_official_reference() {
        // 期望值由官方 edge-tts 的 generate_sec_ms_gec_v2(1790000000.0) 生成
        assert_eq!(
            sec_ms_gec_at(1_790_000_000.0),
            "D4216A7D3DE0C94F-91D741832FD084A110FDAD52BE2FFA569C6EA5F7D06A9429380A398738F4559A"
        );
    }

    #[test]
    fn catalog_has_edge_voices() {
        let c = edge_voice_catalog();
        assert!(c.len() >= 8);
        assert!(c.iter().any(|v| v.code == "zh-CN-YunxiNeural"));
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
    // 原版 `Huoshan.GetVoiceList2()` 全表 85 个（中文 74 / 美式英语 3 / 日语 8），desc 取原版 `MapLanguageDesc`
    let v = |n: &str, c: &str, d: &str| VoiceItem { name: n.into(), code: c.into(), desc: d.into() };
    vec![
        v("小何 2.0", "zh_female_xiaohe_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("Vivi 2.0", "zh_female_vv_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("清新女声 2.0", "zh_female_qingxinnvsheng_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("甜美小源 2.0", "zh_female_tianmeixiaoyuan_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("甜美桃子 2.0", "zh_female_tianmeitaozi_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("爽快思思 2.0", "zh_female_shuangkuaisisi_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("邻家女孩 2.0", "zh_female_linjianvhai_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("魅力女友 2.0", "zh_female_meilinvyou_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("流畅女声 2.0", "zh_female_liuchangnv_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("知性灿灿 2.0", "zh_female_cancan_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("撒娇学妹 2.0", "zh_female_sajiaoxuemei_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("鸡汤女 2.0", "zh_female_jitangnv_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("温柔妈妈 2.0", "zh_female_wenroumama_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("TVB女声 2.0", "zh_female_tvbnv_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("俏皮女声 2.0", "zh_female_qiaopinv_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("直率英子 2.0", "zh_female_zhishuaiyingzi_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("亲切女声 2.0", "zh_female_qinqienv_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("文静毛毛 2.0", "zh_female_wenjingmaomao_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("知性女声 2.0", "zh_female_zhixingnv_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("清澈梓梓 2.0", "zh_female_qingchezizi_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("甜美悦悦 2.0", "zh_female_tianmeiyueyue_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("心灵鸡汤 2.0", "zh_female_xinlingjitang_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("柔美女友 2.0", "zh_female_roumeinvyou_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("温柔小雅 2.0", "zh_female_wenrouxiaoya_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("少儿故事 2.0", "zh_female_shaoergushi_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("Tina老师 2.0", "zh_female_yingyujiaoxue_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("暖阳女声 2.0", "zh_female_kefunvsheng_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("儿童绘本 2.0", "zh_female_xiaoxue_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("黑猫侦探社咪仔 2.0", "zh_female_mizai_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("佩奇猪 2.0", "zh_female_peiqi_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("樱桃丸子 2.0", "zh_female_yingtaowanzi_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("婆婆 2.0", "zh_female_popo_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("高冷御姐 2.0", "zh_female_gaolengyujie_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("女雷神 2.0", "zh_female_nvleishen_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("武则天 2.0", "zh_female_wuzetian_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("顾姐 2.0", "zh_female_gujie_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("林潇", "zh_female_linxiao_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("玲玲姐姐", "zh_female_lingling_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("春日部姐姐", "zh_female_chunribu_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("感冒电音姐姐", "zh_female_ganmaodianyin_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("古风少御", "zh_female_gufengshaoyu_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("魅力苏菲 2.0", "zh_female_sophie_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("云舟 2.0", "zh_male_m191_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("小天 2.0", "zh_male_taocheng_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("刘飞 2.0", "zh_male_liufei_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("少年梓辛 2.0", "zh_male_shaonianzixin_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("猴哥 2.0", "zh_male_sunwukong_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("大壹 2.0", "zh_male_dayi_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("儒雅逸辰 2.0", "zh_male_ruyayichen_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("解说小明 2.0", "zh_male_jieshuoxiaoming_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("译制片男 2.0", "zh_male_yizhipiannan_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("邻家男孩 2.0", "zh_male_linjiananhai_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("儒雅青年 2.0", "zh_male_ruyaqingnian_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("温暖阿虎 Alvin 2.0", "zh_male_wennuanahu_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("奶气萌娃 2.0", "zh_male_naiqimengwa_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("傲娇霸总 2.0", "zh_male_aojiaobazong_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("懒音绵宝 2.0", "zh_male_lanyinmianbao_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("快乐小东 2.0", "zh_male_kuailexiaodong_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("开朗学长 2.0", "zh_male_kailangxuezhang_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("悠悠君子 2.0", "zh_male_youyoujunzi_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("清爽男大 2.0", "zh_male_qingshuangnanda_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("渊博小叔 2.0", "zh_male_yuanboxiaoshu_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("阳光青年 2.0", "zh_male_yangguangqingnian_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("温柔小哥 2.0", "zh_male_wenrouxiaoge_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("东方浩然 2.0", "zh_male_dongfanghaoran_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("天才童声 2.0", "zh_male_tiancaitongsheng_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("广告解说 2.0", "zh_male_guanggaojieshuo_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("四郎 2.0", "zh_male_silang_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("擎苍 2.0", "zh_male_qingcang_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("熊二 2.0", "zh_male_xionger_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("鲁班七号", "zh_male_lubanqihao_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("唐僧", "zh_male_tangseng_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("庄周", "zh_male_zhuangzhou_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("猪八戒", "zh_male_zhubajie_uranus_bigtts", "中文 · 支持30+语种识别"),
        v("Tim", "en_male_tim_uranus_bigtts", "美式英语"),
        v("Dacey", "en_female_dacey_uranus_bigtts", "美式英语"),
        v("Stokie", "en_female_stokie_uranus_bigtts", "美式英语"),
        v("Minimi", "ja_female_minimi_uranus_bigtts", "日语"),
        v("Bonnie", "ja_female_bv024_uranus_bigtts", "日语"),
        v("Ken", "ja_male_bv524_uranus_bigtts", "日语"),
        v("Hana", "ja_female_bv522_uranus_bigtts", "日语"),
        v("Lily", "ja_female_bv523_uranus_bigtts", "日语"),
        v("Shirou", "ja_female_shirou_uranus_bigtts", "日语"),
        v("Poppy", "ja_female_bv520_uranus_bigtts", "日语"),
        v("Aoi", "ja_female_bv521_uranus_bigtts", "日语"),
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

pub fn b64_encode(src: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(src.len().div_ceil(3) * 4);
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

// ---------------------------------------------------------------- 火山 ASR（原版 VolcanoAsrHelper）

/// 火山录音文件识别配置：ApiKey / ResourceId 来自「字幕提取配置」，upload_key 为算力平台 Key（原版 Tools.GetAIKey）
#[derive(Debug, Clone, Default)]
pub struct VolcanoAsrCfg {
    pub api_key: String,
    pub resource_id: String,
    pub upload_key: String,
    /// 上传接口，空则用原版默认 https://api.xinruiai.cn/JikeUpload/Upload
    pub upload_url: String,
}

const VOLCANO_SUBMIT_URL: &str = "https://openspeech.bytedance.com/api/v3/auc/bigmodel/submit";
const VOLCANO_QUERY_URL: &str = "https://openspeech.bytedance.com/api/v3/auc/bigmodel/query";
const JIKE_UPLOAD_URL: &str = "https://api.xinruiai.cn/JikeUpload/Upload";

fn new_request_id() -> String {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{:032x}", n ^ ((std::process::id() as u128) << 96))
}

fn audio_format_of(p: &Path) -> &'static str {
    match p.extension().and_then(|e| e.to_str()).map(|x| x.to_ascii_lowercase()).as_deref() {
        Some("wav") => "wav",
        Some("m4a") => "m4a",
        Some("ogg") => "ogg",
        Some("flac") => "flac",
        Some("aac") => "aac",
        _ => "mp3",
    }
}

fn header_str(h: &reqwest::header::HeaderMap, name: &str) -> String {
    h.get(name).and_then(|v| v.to_str().ok()).unwrap_or("").to_string()
}

/// 原版 Api.JikeUploadFile：multipart 上传音频到中转站，拿公网 URL 给火山提交任务用
async fn jike_upload_audio(cfg: &VolcanoAsrCfg, audio: &Path) -> Result<String> {
    if cfg.upload_key.trim().is_empty() {
        bail!("请先在首页配置 API Key（火山字幕识别上传音频需要）");
    }
    let url = if cfg.upload_url.trim().is_empty() { JIKE_UPLOAD_URL } else { cfg.upload_url.trim() };
    let bytes = std::fs::read(audio).with_context(|| format!("读取音频失败：{}", audio.display()))?;
    let fname = audio.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_else(|| "audio.mp3".into());
    let mime = if fname.ends_with(".mp3") { "audio/mpeg" } else { "application/octet-stream" };
    let boundary = format!("----sujian{}", new_request_id());
    let mut body: Vec<u8> = Vec::with_capacity(bytes.len() + 1024);
    body.extend(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"purpose\"\r\n\r\nfile-url\r\n").as_bytes());
    body.extend(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"key\"\r\n\r\n{}\r\n", cfg.upload_key.trim()).as_bytes());
    body.extend(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{fname}\"\r\nContent-Type: {mime}\r\n\r\n").as_bytes());
    body.extend(&bytes);
    body.extend(format!("\r\n--{boundary}--\r\n").as_bytes());
    let c = client(1800)?;
    let r = c
        .post(url)
        .header(reqwest::header::CONTENT_TYPE, format!("multipart/form-data; boundary={boundary}"))
        .body(body)
        .send()
        .await
        .with_context(|| format!("上传音频到 {url} 失败"))?;
    let status = r.status();
    let text = r.text().await.unwrap_or_default();
    if !status.is_success() {
        bail!("上传音频失败 HTTP {}：{}", status.as_u16(), text.chars().take(300).collect::<String>());
    }
    let v: serde_json::Value = serde_json::from_str(&text).context("上传接口返回解析失败")?;
    let code = v.get("code").and_then(|x| x.as_i64()).unwrap_or(-1);
    let file_url = v.pointer("/data/url").and_then(|x| x.as_str()).unwrap_or("").to_string();
    if code != 1 || file_url.is_empty() {
        let msg = v.get("msg").and_then(|x| x.as_str()).unwrap_or("未知错误");
        bail!("上传失败：{msg}");
    }
    Ok(file_url)
}

fn volcano_body_error(resp: &str, prefix: &str) -> Result<()> {
    if resp.trim().is_empty() {
        return Ok(());
    }
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(resp) {
        let code = v
            .get("code")
            .and_then(|x| x.as_str().map(|s| s.to_string()).or_else(|| x.as_i64().map(|n| n.to_string())))
            .or_else(|| v.pointer("/resp/code").and_then(|x| x.as_str().map(|s| s.to_string())))
            .unwrap_or_default();
        if code.is_empty() || code == "1000" || code == "20000000" || code == "0" {
            return Ok(());
        }
        let msg = v
            .get("message")
            .and_then(|x| x.as_str())
            .or_else(|| v.pointer("/resp/message").and_then(|x| x.as_str()))
            .unwrap_or("未知错误");
        bail!("{prefix}(code={code}): {msg}");
    }
    Ok(())
}

/// 原版 VolcanoAsrHelper.RecognizeFileToSrtItemsAsync：上传 → submit → 轮询 query → utterances 转时间段
pub async fn volcano_asr(cfg: &VolcanoAsrCfg, audio: &Path) -> Result<AsrOut> {
    if cfg.api_key.trim().is_empty() {
        bail!("火山字幕识别未配置 ApiKey");
    }
    let resource_id = if cfg.resource_id.trim().is_empty() { "volc.seedasr.auc" } else { cfg.resource_id.trim() };
    let file_url = jike_upload_audio(cfg, audio).await?;
    let request_id = new_request_id();
    let fmt = audio_format_of(audio);
    let c = client(120)?;
    // 1) submit
    let submit_body = serde_json::json!({
        "user": { "uid": "xinrui_zimu_test" },
        "audio": { "format": fmt, "url": file_url },
        "request": {
            "model_name": "bigmodel",
            "enable_itn": true,
            "enable_punc": true,
            "enable_ddc": true,
            "enable_vad_seg": true,
            "show_utterances": true
        }
    });
    let r = c
        .post(VOLCANO_SUBMIT_URL)
        .header("X-Api-Key", cfg.api_key.trim())
        .header("X-Api-Resource-Id", resource_id)
        .header("X-Api-Request-Id", &request_id)
        .header("X-Api-Sequence", "-1")
        .json(&submit_body)
        .send()
        .await
        .context("请求火山提交接口失败")?;
    let status_code = header_str(r.headers(), "X-Api-Status-Code");
    let message = header_str(r.headers(), "X-Api-Message");
    let http = r.status();
    let resp_text = r.text().await.unwrap_or_default();
    if !status_code.is_empty() && status_code != "20000000" {
        bail!("提交识别任务失败(code={status_code}): {}", if message.is_empty() { "未知错误" } else { message.as_str() });
    }
    if !http.is_success() {
        bail!("提交识别任务失败(HTTP {}): {}", http.as_u16(), resp_text.chars().take(300).collect::<String>());
    }
    volcano_body_error(&resp_text, "提交识别任务失败")?;
    // 2) query 轮询
    let c2 = client(60)?;
    let mut result_obj: Option<serde_json::Value> = None;
    for _ in 0..120 {
        let r = c2
            .post(VOLCANO_QUERY_URL)
            .header("X-Api-Key", cfg.api_key.trim())
            .header("X-Api-Resource-Id", resource_id)
            .header("X-Api-Request-Id", &request_id)
            .header("X-Api-Sequence", "-1")
            .json(&serde_json::json!({ "id": request_id }))
            .send()
            .await
            .context("请求火山查询接口失败")?;
        let status_code = header_str(r.headers(), "X-Api-Status-Code");
        let message = header_str(r.headers(), "X-Api-Message");
        let resp_text = r.text().await.unwrap_or_default();
        if status_code == "20000003" {
            bail!("未检测到人声（静音或无效音频）。");
        }
        if !status_code.is_empty()
            && status_code != "20000000"
            && status_code != "20000001"
            && status_code != "20000002"
        {
            bail!("识别失败(code={status_code}): {}", if message.is_empty() { "未知错误" } else { message.as_str() });
        }
        volcano_body_error(&resp_text, "识别失败")?;
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&resp_text) {
            let has_text = v
                .pointer("/result/text")
                .and_then(|x| x.as_str())
                .map(|s| !s.is_empty())
                .unwrap_or(false);
            let has_utt = v
                .pointer("/result/utterances")
                .and_then(|x| x.as_array())
                .map(|a| !a.is_empty())
                .unwrap_or(false)
                || v.get("utterances").and_then(|x| x.as_array()).map(|a| !a.is_empty()).unwrap_or(false);
            if has_text || has_utt {
                result_obj = Some(v);
                break;
            }
        }
        tokio::time::sleep(Duration::from_secs(3)).await;
    }
    let obj = result_obj.ok_or_else(|| anyhow::anyhow!("识别超时，请稍后重试。"))?;
    let utts = obj
        .pointer("/result/utterances")
        .and_then(|x| x.as_array())
        .or_else(|| obj.get("utterances").and_then(|x| x.as_array()));
    let mut segments: Vec<sj_media::Segment> = Vec::new();
    if let Some(arr) = utts {
        for it in arr {
            let text = it.get("text").and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
            if text.is_empty() {
                continue;
            }
            let sta = it.get("start_time").and_then(|x| x.as_f64()).unwrap_or(0.0) / 1000.0;
            let end = it.get("end_time").and_then(|x| x.as_f64()).unwrap_or(0.0) / 1000.0;
            segments.push(sj_media::Segment { start: sta, end: end.max(sta + 0.05), text });
        }
    }
    if segments.is_empty() {
        if let Some(t) = obj.pointer("/result/text").and_then(|x| x.as_str()) {
            if !t.trim().is_empty() {
                segments.push(sj_media::Segment { start: 0.0, end: 0.05, text: t.trim().to_string() });
            }
        }
    }
    Ok(AsrOut { language: "zh".into(), segments })
}

// ──────────────────────────── 视频多模态分析（原版 Api.Fcuntion_FenxiFile 链路）────────────────────────────

/// 原版 `Api.JikeUploadFile`：通用 multipart 上传，返回公网 URL。
pub async fn jike_upload_file(file: &Path, key: &str, mime: &str) -> Result<String> {
    if key.trim().is_empty() {
        bail!("请先配置 API Key（上传文件需要）");
    }
    let bytes = std::fs::read(file).with_context(|| format!("读取文件失败：{}", file.display()))?;
    let fname = file
        .file_name()
        .map(|x| x.to_string_lossy().to_string())
        .unwrap_or_else(|| "file.bin".into());
    let boundary = format!("----sujian{}", new_request_id());
    let mut body: Vec<u8> = Vec::with_capacity(bytes.len() + 1024);
    body.extend(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"purpose\"\r\n\r\nfile-url\r\n").as_bytes());
    body.extend(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"key\"\r\n\r\n{}\r\n", key.trim()).as_bytes());
    body.extend(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{fname}\"\r\nContent-Type: {mime}\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend(&bytes);
    body.extend(format!("\r\n--{boundary}--\r\n").as_bytes());
    let c = client(1800)?;
    let r = c
        .post(JIKE_UPLOAD_URL)
        .header(reqwest::header::CONTENT_TYPE, format!("multipart/form-data; boundary={boundary}"))
        .body(body)
        .send()
        .await
        .context("上传文件失败")?;
    let status = r.status();
    let text = r.text().await.unwrap_or_default();
    if !status.is_success() {
        bail!("上传文件失败 HTTP {}：{}", status.as_u16(), text.chars().take(300).collect::<String>());
    }
    let v: serde_json::Value = serde_json::from_str(&text).context("上传接口返回解析失败")?;
    let code = v.get("code").and_then(|x| x.as_i64()).unwrap_or(-1);
    let file_url = v.pointer("/data/url").and_then(|x| x.as_str()).unwrap_or("").to_string();
    if code != 1 || file_url.is_empty() {
        let msg = v.get("msg").and_then(|x| x.as_str()).unwrap_or("未知错误");
        bail!("上传失败：{msg}");
    }
    Ok(file_url)
}

const FENXI_SUBMIT_URL: &str = "https://api.xinruiai.cn/AIModel/Fcuntion_FenxiFile";
const FENXI_QUERY_URL: &str = "https://api.xinruiai.cn/AIModel/Fcuntion_GetFenxiFileResult";
const REVERSE_SUBMIT_URL: &str = "https://api.xinruiai.cn/AIModel/Fcuntion_ReverseVideoPrompt";
const REVERSE_QUERY_URL: &str = "https://api.xinruiai.cn/AIModel/Fcuntion_GetReverseVideoPrompt";

/// 原版 `ToolsReverseVideoPrompt`：上传（已压到 480 短边）→ 提交 `reverse-video-prompt` 任务 → 每 3s 轮询到成功/失败。
/// 原版注释「不超时，直到成功或失败」，这里给 1 小时上限避免永久挂住。
pub async fn reverse_video_prompt(key: &str, file: &Path) -> Result<String> {
    if key.trim().is_empty() {
        bail!("请先配置 AI Key。");
    }
    let mime = match file
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
        .as_str()
    {
        "mov" => "video/quicktime",
        "mkv" => "video/x-matroska",
        "webm" => "video/webm",
        "avi" => "video/x-msvideo",
        _ => "video/mp4",
    };
    let file_url = jike_upload_file(file, key, mime).await?;
    let c = client(300)?;
    let r = c
        .post(REVERSE_SUBMIT_URL)
        .form(&[("model_code", "reverse-video-prompt"), ("key", key.trim()), ("file_url", file_url.as_str())])
        .send()
        .await
        .context("提交反推任务失败")?;
    let text = r.text().await.unwrap_or_default();
    let v: serde_json::Value = serde_json::from_str(&text).context("提交反推任务返回解析失败")?;
    let code = v.get("code").and_then(|x| x.as_i64()).unwrap_or(-1);
    let task_id = v.pointer("/data/task_id").and_then(|x| x.as_str()).unwrap_or("").to_string();
    if code != 1 || task_id.is_empty() {
        let msg = v.get("msg").and_then(|x| x.as_str()).unwrap_or("提交失败");
        bail!("{msg}");
    }
    let c2 = client(60)?;
    for _ in 0..1200 {
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        let r = c2
            .post(REVERSE_QUERY_URL)
            .form(&[("task_id", task_id.as_str())])
            .send()
            .await
            .context("查询反推结果失败")?;
        let text = r.text().await.unwrap_or_default();
        let v: serde_json::Value = match serde_json::from_str(&text) {
            Ok(v) => v,
            Err(_) => continue,
        };
        let code = v.get("code").and_then(|x| x.as_i64()).unwrap_or(-1);
        if code != 1 {
            let msg = v.get("msg").and_then(|x| x.as_str()).unwrap_or("查询反推结果失败");
            bail!("{msg}");
        }
        let status = v.pointer("/data/status").and_then(|x| x.as_str()).unwrap_or("");
        if status == "completed" || status == "succeed" {
            let content = v.pointer("/data/content").and_then(|x| x.as_str()).unwrap_or("");
            return Ok(content.to_string());
        }
        if status == "failed" || status == "fail" {
            let msg = v.pointer("/data/msg").and_then(|x| x.as_str()).unwrap_or("反推失败");
            bail!("反推失败：{msg}");
        }
    }
    bail!("反推超时（超过 1 小时）");
}


// ---------------------------------------------------------------- 对口型（原版 ToolsImgDuiKouXing / ToolsVideoDuiKouXing）
const IMG_DUIKOU_SUBMIT_URL: &str = "https://api.xinruiai.cn/AIModel/Fcuntion_ImgDuiKouXing";
const IMG_DUIKOU_QUERY_URL: &str = "https://api.xinruiai.cn/AIModel/Fcuntion_GetImgDuiKouXing";
const DUIKOU_SUBMIT_URL: &str = "https://api.xinruiai.cn/AIModel/Fcuntion_DuiKouXing";
const DUIKOU_QUERY_URL: &str = "https://api.xinruiai.cn/AIModel/Fcuntion_GetDuiKouXing";
const AI_MODEL_LIST_URL: &str = "https://api.xinruiai.cn/AIModel/GetAiModelList";

fn submit_task_id(v: &serde_json::Value, what: &str) -> Result<String> {
    let code = v.get("code").and_then(|x| x.as_i64()).unwrap_or(-1);
    let task_id = v.pointer("/data/task_id").and_then(|x| x.as_str()).unwrap_or("").to_string();
    if code != 1 || task_id.is_empty() {
        let msg = v.get("msg").and_then(|x| x.as_str()).unwrap_or("提交失败");
        bail!("{what}失败：{msg}");
    }
    Ok(task_id)
}

/// 原版 `Api.Fcuntion_ImgDuiKouXing`：图片数字人口播（mode=`audio` 音频驱动 / `text` 文本驱动）
pub async fn submit_img_duikou(
    model_code: &str,
    key: &str,
    audio_url: &str,
    img_url: &str,
    prompt: &str,
    mode: &str,
    content: &str,
) -> Result<String> {
    if key.trim().is_empty() {
        bail!("请先配置 AI Key。");
    }
    let c = client(300)?;
    let r = c
        .post(IMG_DUIKOU_SUBMIT_URL)
        .form(&[
            ("model_code", model_code.trim()),
            ("key", key.trim()),
            ("audio_url", audio_url),
            ("img_url", img_url),
            ("prompt", prompt),
            ("mode", mode),
            ("content", content),
        ])
        .send()
        .await
        .context("提交失败")?;
    let text = r.text().await.unwrap_or_default();
    let v: serde_json::Value = serde_json::from_str(&text).context("提交返回解析失败")?;
    submit_task_id(&v, "提交")
}

/// 原版 `Api.Fcuntion_GetImgDuiKouXing`：返回 `Some(video_url)` 表示完成；`code=0` 继续轮询、`code=-1` 失败
pub async fn query_img_duikou(task_id: &str) -> Result<Option<String>> {
    let c = client(300)?;
    let r = c.post(IMG_DUIKOU_QUERY_URL).form(&[("task_id", task_id)]).send().await.context("查询结果失败")?;
    let text = r.text().await.unwrap_or_default();
    let v: serde_json::Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(_) => return Ok(None),
    };
    let code = v.get("code").and_then(|x| x.as_i64()).unwrap_or(0);
    if code == -1 {
        bail!("{}", v.get("msg").and_then(|x| x.as_str()).unwrap_or("生成失败"));
    }
    let url = v.pointer("/data/video_url").and_then(|x| x.as_str()).unwrap_or("");
    if !url.is_empty() {
        return Ok(Some(url.to_string()));
    }
    Ok(None)
}

/// 原版 `Api.Fcuntion_DuiKouXing`：人物视频对口型
pub async fn submit_duikou(model_code: &str, key: &str, audio_url: &str, video_url: &str) -> Result<String> {
    if key.trim().is_empty() {
        bail!("请先配置 AI Key。");
    }
    let c = client(300)?;
    let r = c
        .post(DUIKOU_SUBMIT_URL)
        .form(&[
            ("model_code", model_code.trim()),
            ("key", key.trim()),
            ("audio_url", audio_url),
            ("video_url", video_url),
        ])
        .send()
        .await
        .context("提交失败")?;
    let text = r.text().await.unwrap_or_default();
    let v: serde_json::Value = serde_json::from_str(&text).context("提交返回解析失败")?;
    submit_task_id(&v, "提交")
}

pub async fn query_duikou(task_id: &str) -> Result<Option<String>> {
    let c = client(300)?;
    let r = c.post(DUIKOU_QUERY_URL).form(&[("task_id", task_id)]).send().await.context("查询结果失败")?;
    let text = r.text().await.unwrap_or_default();
    let v: serde_json::Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(_) => return Ok(None),
    };
    let code = v.get("code").and_then(|x| x.as_i64()).unwrap_or(0);
    if code == -1 {
        bail!("{}", v.get("msg").and_then(|x| x.as_str()).unwrap_or("生成失败"));
    }
    let url = v.pointer("/data/video_url").and_then(|x| x.as_str()).unwrap_or("");
    if !url.is_empty() {
        return Ok(Some(url.to_string()));
    }
    Ok(None)
}

/// 原版 `Api.GetAiModelList`：视频对口型没有固定模型号，取该功能可用列表第一个
pub async fn ai_model_list(function_code: &str) -> Result<Vec<String>> {
    let c = client(60)?;
    let r = c
        .post(AI_MODEL_LIST_URL)
        .form(&[("function_code", function_code)])
        .send()
        .await
        .context("获取模型列表失败")?;
    let text = r.text().await.unwrap_or_default();
    let v: serde_json::Value = serde_json::from_str(&text).context("模型列表解析失败")?;
    let mut out = Vec::new();
    if let Some(arr) = v.get("data").and_then(|x| x.as_array()) {
        for m in arr {
            if let Some(code) = m.get("model_code").and_then(|x| x.as_str()) {
                if !code.trim().is_empty() {
                    out.push(code.to_string());
                }
            }
        }
    }
    Ok(out)
}

/// 原版 `Api.DownloadFileAsync`：把远端成片下载到本地
pub async fn download_file(url: &str, save: &Path) -> Result<()> {
    let c = client(600)?;
    let r = c.get(url).send().await.context("下载成片失败")?;
    let bytes = r.bytes().await.context("读取成片失败")?;
    if let Some(d) = save.parent() {
        std::fs::create_dir_all(d).ok();
    }
    std::fs::write(save, &bytes).map_err(|e| anyhow::anyhow!("写入 {} 失败：{e}", save.display()))?;
    Ok(())
}

const TEXT_EXTRACT_SUBMIT_URL: &str = "https://api.xinruiai.cn/AIModel/Fcuntion_TextExtract";const TEXT_EXTRACT_QUERY_URL: &str = "https://api.xinruiai.cn/AIModel/Fcuntion_GetTextExtract";

/// 原版 `Api.Fcuntion_TextExtract`：提交视频链接提取文案任务，返回 task_id。
pub async fn text_extract_submit(model_code: &str, key: &str, video_url: &str) -> Result<String> {
    if key.trim().is_empty() {
        bail!("请先配置 AI Key。");
    }
    let mc = if model_code.trim().is_empty() { "text_extract" } else { model_code.trim() };
    let c = client(120)?;
    let r = c
        .post(TEXT_EXTRACT_SUBMIT_URL)
        .form(&[("model_code", mc), ("key", key.trim()), ("video_url", video_url.trim())])
        .send()
        .await
        .context("提交提取任务失败")?;
    let text = r.text().await.unwrap_or_default();
    let v: serde_json::Value = serde_json::from_str(&text).context("提交提取任务返回解析失败")?;
    let code = v.get("code").and_then(|x| x.as_i64()).unwrap_or(-1);
    let task_id = v.pointer("/data/task_id").and_then(|x| x.as_str()).unwrap_or("").to_string();
    if code != 1 || task_id.is_empty() {
        let msg = v.get("msg").and_then(|x| x.as_str()).unwrap_or("提交失败");
        bail!("{msg}");
    }
    Ok(task_id)
}

/// 原版 `Api.Fcuntion_GetTextExtract`：查询一次。返回 `Ok(Some(content))` 表示完成，`Ok(None)` 表示仍在处理。
pub async fn text_extract_query(task_id: &str) -> Result<Option<String>> {
    let c = client(60)?;
    let r = c
        .post(TEXT_EXTRACT_QUERY_URL)
        .form(&[("task_id", task_id)])
        .send()
        .await
        .context("查询结果失败")?;
    let text = r.text().await.unwrap_or_default();
    let v: serde_json::Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(_) => return Ok(None),
    };
    let code = v.get("code").and_then(|x| x.as_i64()).unwrap_or(-1);
    if code == -1 {
        let msg = v.get("msg").and_then(|x| x.as_str()).unwrap_or("提取失败");
        bail!("{msg}");
    }
    let status = v.pointer("/data/status").and_then(|x| x.as_str()).unwrap_or("");
    if status == "completed" {
        let content = v.pointer("/data/content").and_then(|x| x.as_str()).unwrap_or("").to_string();
        return Ok(Some(content));
    }
    Ok(None)
}

/// 原版 `PollTextExtract`：每 3s 查一次直到 completed 或 code=-1（失败）。
pub async fn text_extract_poll(task_id: &str) -> Result<String> {
    for _ in 0..1200 {
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        if let Some(content) = text_extract_query(task_id).await? {
            return Ok(content);
        }
    }
    bail!("提取超时");
}

/// 原版 `RecognizeVideoAsync` + `SubmitAndPollFenxiAsync`：上传视频 → 模型链提交任务 → 每 3s 轮询（最多 120 次）→ 返回 content。/// 模型链：`model_code`（空则 `qwen3.8-max-econ`）→ `gemini-3.5-flash-lite-direct`，前一个失败自动切换下一个。
pub async fn fenxi_video_file(model_code: &str, key: &str, file: &Path, prompt: &str) -> Result<String> {
    let mc = if model_code.trim().is_empty() { "qwen3.8-max-econ" } else { model_code.trim() };
    let ext = file
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let mime = match ext.as_str() {
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "mkv" => "video/x-matroska",
        "flv" => "video/x-flv",
        "avi" => "video/x-msvideo",
        "webm" => "video/webm",
        _ => "application/octet-stream",
    };
    let file_url = jike_upload_file(file, key, mime).await?;
    let mut chain: Vec<String> = vec![mc.to_string()];
    if mc != "gemini-3.5-flash-lite-direct" {
        chain.push("gemini-3.5-flash-lite-direct".into());
    }
    let mut last_err: Option<anyhow::Error> = None;
    for model in &chain {
        match fenxi_submit_and_poll(model, key, &file_url, prompt).await {
            Ok(s) => return Ok(s),
            Err(e) => last_err = Some(e),
        }
    }
    Err(last_err.unwrap_or_else(|| anyhow::anyhow!("视频识别失败：未知错误")))
}

async fn fenxi_submit_and_poll(model: &str, key: &str, file_url: &str, prompt: &str) -> Result<String> {
    let c = client(300)?;
    let submit_body = serde_json::json!({
        "model_code": model,
        "key": key,
        "file_url": file_url,
        "prompt": prompt,
        "is_async": true
    });
    let r = c.post(FENXI_SUBMIT_URL).json(&submit_body).send().await.context("提交视频识别任务失败")?;
    let text = r.text().await.unwrap_or_default();
    let v: serde_json::Value = serde_json::from_str(&text).context("提交识别任务返回解析失败")?;
    let code = v.get("code").and_then(|x| x.as_i64()).unwrap_or(-1);
    let task_id = v.pointer("/data/task_id").and_then(|x| x.as_str()).unwrap_or("").to_string();
    if code != 1 || task_id.is_empty() {
        let msg = v.get("msg").and_then(|x| x.as_str()).unwrap_or("提交识别任务失败");
        bail!("{msg}");
    }
    let c2 = client(60)?;
    for _ in 0..120 {
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        let r = c2
            .post(FENXI_QUERY_URL)
            .header(reqwest::header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(format!("task_id={task_id}"))
            .send()
            .await
            .context("查询识别结果失败")?;
        let text = r.text().await.unwrap_or_default();
        let v: serde_json::Value = match serde_json::from_str(&text) {
            Ok(v) => v,
            Err(_) => continue,
        };
        let code = v.get("code").and_then(|x| x.as_i64()).unwrap_or(-1);
        if code != 1 {
            let msg = v.get("msg").and_then(|x| x.as_str()).unwrap_or("查询识别结果失败");
            bail!("{msg}");
        }
        let status = v.pointer("/data/status").and_then(|x| x.as_str()).unwrap_or("");
        if status == "succeed" {
            let content = v.pointer("/data/content").and_then(|x| x.as_str()).unwrap_or("");
            if content.is_empty() {
                bail!("识别结果为空");
            }
            return Ok(content.to_string());
        }
        if status == "failed" || status == "fail" {
            let msg = v.pointer("/data/msg").and_then(|x| x.as_str()).unwrap_or("识别失败");
            bail!("识别失败：{msg}");
        }
    }
    bail!("视频识别超时");
}

// ── 画面识别（原版 `ToolsFrameRecognition` → `Api.CreateTaskIdAsync` / `AnalyzeFramesAsync`）──
const CREATE_TASK_URL: &str = "https://api.xinruiai.cn/AIModel/CreateTaskId";
const FRAMES_B64_URL: &str = "https://api.xinruiai.cn/AIModel/Video_FenxiFileBase64";

/// 画面理解模型（原版硬编码 `qwen3-vl-flash`）
pub const FRAMES_MODEL: &str = "qwen3-vl-flash";

fn extract_task_id(v: &serde_json::Value) -> String {
    if let Some(s) = v.get("data").and_then(|x| x.as_str()) {
        if !s.is_empty() {
            return s.to_string();
        }
    }
    for p in ["/data/task_id", "/data/taskId", "/data/id"] {
        if let Some(s) = v.pointer(p).and_then(|x| x.as_str()) {
            return s.to_string();
        }
    }
    String::new()
}

/// 原版 `Api.CreateTaskIdAsync`：请求体 `{model_code:"qwen3-vl-flash", key, balance:200}`，返回 task_id
pub async fn create_task_id(key: &str, _scene_count: usize) -> Result<String> {
    if key.trim().is_empty() {
        bail!("请先配置 AI Key。");
    }
    let c = client(60)?;
    let body = serde_json::json!({
        "model_code": FRAMES_MODEL,
        "key": key.trim(),
        "balance": 200
    });
    let r = c.post(CREATE_TASK_URL).json(&body).send().await.context("创建画面识别任务失败")?;
    let text = r.text().await.unwrap_or_default();
    let v: serde_json::Value = serde_json::from_str(&text).context("创建任务返回解析失败")?;
    let code = v.get("code").and_then(|x| x.as_i64()).unwrap_or(-1);
    if code != 1 {
        let msg = v.get("msg").and_then(|x| x.as_str()).unwrap_or("创建画面识别任务失败");
        bail!("{msg}");
    }
    Ok(extract_task_id(&v))
}

/// 原版 `Api.AnalyzeFramesAsync`：`{model_code, key, vieo_url:[base64...], prompt, task_id}` → `data.content`
pub async fn analyze_frames(key: &str, imgs: &[String], prompt: &str, task_id: &str) -> Result<String> {
    if key.trim().is_empty() {
        bail!("请先配置 AI Key。");
    }
    if imgs.is_empty() {
        bail!("没有可识别的画面帧");
    }
    let c = client(300)?;
    let body = serde_json::json!({
        "model_code": FRAMES_MODEL,
        "key": key.trim(),
        "vieo_url": imgs,
        "prompt": prompt,
        "task_id": task_id
    });
    let r = c.post(FRAMES_B64_URL).json(&body).send().await.context("画面识别请求失败")?;
    let text = r.text().await.unwrap_or_default();
    let v: serde_json::Value = serde_json::from_str(&text).context("画面识别返回解析失败")?;
    let code = v.get("code").and_then(|x| x.as_i64()).unwrap_or(-1);
    if code != 1 {
        let msg = v.get("msg").and_then(|x| x.as_str()).unwrap_or("画面识别失败");
        bail!("{msg}");
    }
    Ok(v
        .pointer("/data/content")
        .and_then(|x| x.as_str())
        .or_else(|| v.get("data").and_then(|x| x.as_str()))
        .unwrap_or("")
        .to_string())
}
