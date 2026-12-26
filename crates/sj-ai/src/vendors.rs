//! 阿里云 NLS / 腾讯云 / 云端阿里克隆 三条配音通道。
//!
//! 全部按原版 C# 逐字对齐（`Aliyun.cs:921,964`、`Tencent.cs:426`、`Api.cs:809`、`DuanJuJieshuo.cs:2854-2957`），
//! 包括签名算法、端点、采样率和参数换算公式。改动任何一处都会让声音/语速与原版不一致。

use anyhow::{bail, Context, Result};

use crate::hash::{b64_encode, hex_lower, hmac_sha1, hmac_sha256, sha256};

/// 阿里云 RPC 的 RFC3986 编码（原版 `Aliyun.PercentEncode`：`~` 不编码，空格转 `%20`）
fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.as_bytes() {
        let c = *b as char;
        if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '~') {
            out.push(c);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

// ---------------------------------------------------------------- 阿里云 NLS

pub struct AliyunTts {
    pub access_key_id: String,
    pub access_key_secret: String,
    pub appkey: String,
    pub voice: String,
    /// 倍率（1.0 = 原速），换算成 NLS 的整数百分比
    pub speed: f32,
    pub pitch: f32,
    pub volume: f32,
}

impl AliyunTts {
    /// 原版 `DuanJuJieshuo` 的换算：`speech_rate=(speed-1)*1000`、`pitch_rate=(pitch-1)*1000`、`volume*50`
    pub fn rates(&self) -> (i32, i32, i32) {
        let sp = (((self.speed - 1.0) * 1000.0).round() as i32).clamp(-500, 500);
        let pi = (((self.pitch - 1.0) * 1000.0).round() as i32).clamp(-500, 500);
        let vo = ((self.volume * 50.0).round() as i32).clamp(0, 100);
        (sp, pi, vo)
    }
}

/// 换 NLS Token（原版 `Aliyun.CreateToken`：RPC v1 签名 + HMAC-SHA1 + Base64）
pub async fn aliyun_token(access_key_id: &str, access_key_secret: &str) -> Result<String> {
    if access_key_id.trim().is_empty() || access_key_secret.trim().is_empty() {
        bail!("阿里配音未配置 AccessKeyId / AccessKeySecret");
    }
    let ts = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let nonce = format!(
        "{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    );
    // 必须按 key 的序数字典排序后拼 query
    let mut params = vec![
        ("AccessKeyId", access_key_id.trim().to_string()),
        ("Action", "CreateToken".into()),
        ("Format", "JSON".into()),
        ("RegionId", "cn-shanghai".into()),
        ("SignatureMethod", "HMAC-SHA1".into()),
        ("SignatureNonce", nonce),
        ("SignatureVersion", "1.0".into()),
        ("Timestamp", ts),
        ("Version", "2019-02-28".into()),
    ];
    params.sort_by(|a, b| a.0.cmp(b.0));
    let query = params
        .iter()
        .map(|(k, v)| format!("{k}={}", percent_encode(v)))
        .collect::<Vec<_>>()
        .join("&");
    let to_sign = format!("GET&%2F&{}", percent_encode(&query));
    let key = format!("{}&", access_key_secret.trim());
    let sig = b64_encode(&hmac_sha1(key.as_bytes(), to_sign.as_bytes()));
    let url = format!(
        "https://nls-meta.cn-shanghai.aliyuncs.com/?{query}&Signature={}",
        percent_encode(&sig)
    );
    let c = crate::client(30)?;
    let txt = c
        .get(&url)
        .send()
        .await
        .context("请求阿里 Token 失败")?
        .text()
        .await
        .context("读取阿里 Token 返回失败")?;
    let v: serde_json::Value = serde_json::from_str(&txt).unwrap_or(serde_json::Value::Null);
    if let Some(id) = v.get("Token").and_then(|t| t.get("Id")).and_then(|i| i.as_str()) {
        return Ok(id.to_string());
    }
    let msg = v
        .get("ErrMsg")
        .or_else(|| v.get("Message"))
        .and_then(|x| x.as_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| txt.chars().take(200).collect());
    bail!("获取阿里 Token 失败：{msg}")
}

/// 阿里 NLS 合成（原版 `Aliyun.CreateMp3`：GET `stream/v1/tts`，mp3 / 16000）
pub async fn aliyun_tts(p: &AliyunTts, text: &str) -> Result<Vec<u8>> {
    if text.trim().is_empty() {
        bail!("配音文本为空");
    }
    if p.appkey.trim().is_empty() {
        bail!("阿里配音未配置 Appkey（NLS 项目 appkey）");
    }
    let token = aliyun_token(&p.access_key_id, &p.access_key_secret).await?;
    let (speech_rate, pitch_rate, volume) = p.rates();
    let url = format!(
        "https://nls-gateway-cn-shanghai.aliyuncs.com/stream/v1/tts?appkey={}&token={}&text={}&format=mp3&sample_rate=16000&voice={}&volume={}&speech_rate={}&pitch_rate={}",
        percent_encode(p.appkey.trim()),
        percent_encode(&token),
        percent_encode(text),
        percent_encode(p.voice.trim()),
        volume,
        speech_rate,
        pitch_rate
    );
    let c = crate::client(120)?;
    let r = c.get(&url).send().await.context("请求阿里配音失败")?;
    let ok = r.status().is_success();
    let ctype = r
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let bytes = r.bytes().await.context("读取阿里配音音频失败")?.to_vec();
    if !ok || ctype.contains("json") {
        let txt = String::from_utf8_lossy(&bytes);
        let v: serde_json::Value = serde_json::from_str(&txt).unwrap_or(serde_json::Value::Null);
        let msg = v
            .get("message")
            .or_else(|| v.get("Message"))
            .and_then(|x| x.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| txt.chars().take(200).collect());
        bail!("阿里配音失败：{msg}");
    }
    if bytes.len() < 100 {
        bail!("阿里配音返回音频过短（{} 字节）", bytes.len());
    }
    Ok(bytes)
}

// ---------------------------------------------------------------- 腾讯云

pub struct TencentTts {
    pub secret_id: String,
    pub secret_key: String,
    pub voice_type: String,
    pub speed: f32,
    pub volume: f32,
    /// 语种 / 模型 / 采样率来自原版音色表（`tencent_voice_meta`）
    pub primary_language: i32,
    pub model_type: i32,
    pub sample_rate: i32,
}

impl TencentTts {
    /// 原版换算：`speed=(speed-1)*4`（-2~6）、`volume=(volume-1)*10`（-10~10）
    pub fn rates(&self) -> (i32, i32) {
        let sp = (((self.speed - 1.0) * 4.0).round() as i32).clamp(-2, 6);
        let vo = (((self.volume - 1.0) * 10.0).round() as i32).clamp(-10, 10);
        (sp, vo)
    }
}

/// 腾讯云语音合成（原版 `Tencent.CreateMp3`：TC3-HMAC-SHA256 签名 + `TextToVoice`）
pub async fn tencent_tts(p: &TencentTts, text: &str) -> Result<Vec<u8>> {
    if text.trim().is_empty() {
        bail!("配音文本为空");
    }
    if p.secret_id.trim().is_empty() || p.secret_key.trim().is_empty() {
        bail!("腾讯配音未配置 SecretId / SecretKey");
    }
    let (speed, volume) = p.rates();
    let voice: i64 = p
        .voice_type
        .trim()
        .parse()
        .with_context(|| format!("腾讯音色 code 必须是数字：{}", p.voice_type))?;
    let body = serde_json::json!({
        "Text": text,
        "SessionId": format!("{}-{}", std::process::id(), chrono::Utc::now().timestamp_millis()),
        "VoiceType": voice,
        "ModelType": p.model_type,
        "PrimaryLanguage": p.primary_language,
        "Volume": volume,
        "Speed": speed,
        "SampleRate": p.sample_rate,
        "Codec": "mp3"
    })
    .to_string();
    let now = chrono::Utc::now();
    let ts = now.timestamp().to_string();
    let date = now.format("%Y-%m-%d").to_string();
    let host = "tts.tencentcloudapi.com";
    let signed_headers = "content-type;host";
    let canonical_headers =
        format!("content-type:application/json; charset=utf-8\nhost:{host}\n");
    let hashed_payload = hex_lower(&sha256(body.as_bytes()));
    let canonical_request = format!(
        "POST\n/\n\n{canonical_headers}\n{signed_headers}\n{hashed_payload}"
    );
    let scope = format!("{date}/tts/tc3_request");
    let string_to_sign = format!(
        "TC3-HMAC-SHA256\n{ts}\n{scope}\n{}",
        hex_lower(&sha256(canonical_request.as_bytes()))
    );
    let k_date = hmac_sha256(format!("TC3{}", p.secret_key.trim()).as_bytes(), date.as_bytes());
    let k_service = hmac_sha256(&k_date, b"tts");
    let k_signing = hmac_sha256(&k_service, b"tc3_request");
    let signature = hex_lower(&hmac_sha256(&k_signing, string_to_sign.as_bytes()));
    let auth = format!(
        "TC3-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={signed_headers}, Signature={signature}",
        p.secret_id.trim()
    );
    let c = crate::client(120)?;
    let r = c
        .post(format!("https://{host}/"))
        .header("Content-Type", "application/json; charset=utf-8")
        .header("X-TC-Action", "TextToVoice")
        .header("X-TC-Version", "2019-08-23")
        .header("X-TC-Timestamp", &ts)
        .header("Authorization", auth)
        .body(body)
        .send()
        .await
        .context("请求腾讯配音失败")?;
    let txt = r.text().await.context("读取腾讯配音返回失败")?;
    let v: serde_json::Value = serde_json::from_str(&txt).unwrap_or(serde_json::Value::Null);
    let resp = v.get("Response").cloned().unwrap_or(serde_json::Value::Null);
    if resp.is_null() {
        bail!("腾讯配音返回格式异常：{}", txt.chars().take(200).collect::<String>());
    }
    if let Some(e) = resp.get("Error") {
        bail!(
            "腾讯配音失败({}): {}",
            e.get("Code").and_then(|x| x.as_str()).unwrap_or(""),
            e.get("Message").and_then(|x| x.as_str()).unwrap_or("")
        );
    }
    let audio = resp
        .get("Audio")
        .and_then(|x| x.as_str())
        .context("腾讯配音未返回音频数据")?;
    let bytes = crate::b64_decode(audio)?;
    if bytes.len() < 100 {
        bail!("腾讯配音返回音频过短（{} 字节）", bytes.len());
    }
    Ok(bytes)
}

// ---------------------------------------------------------------- 云端阿里克隆

pub struct CloudCloneTts {
    /// 原版网关基址（原版固定 `https://api.xinruiai.cn`）
    pub base: String,
    pub key: String,
    pub voice_id: String,
    pub model_code: String,
    pub speed: f32,
    pub volume: f32,
}

/// 云端阿里克隆（原版 `Api.SendCopyAudio` → `Fcuntion_SendCopyAudio`，cosyvoice-v3.5-plus）
///
/// 返回的是音频下载地址，需要再取一次；`volume` 传 `round(volume*50)`、`rate` 传倍率。
pub async fn cloud_clone_tts(p: &CloudCloneTts, text: &str) -> Result<Vec<u8>> {
    if text.trim().is_empty() {
        bail!("配音文本为空");
    }
    if p.key.trim().is_empty() {
        bail!("云端阿里克隆未配置 Key（原版算力平台 Key）");
    }
    if p.voice_id.trim().is_empty() {
        bail!("云端阿里克隆未选择克隆音色 voice_id");
    }
    let base = if p.base.trim().is_empty() {
        "https://api.xinruiai.cn".to_string()
    } else {
        p.base.trim().trim_end_matches('/').to_string()
    };
    let model = if p.model_code.trim().is_empty() {
        "cosyvoice-v3.5-plus"
    } else {
        p.model_code.trim()
    };
    let body = serde_json::json!({
        "model_code": model,
        "key": p.key.trim(),
        "voice_id": p.voice_id.trim(),
        "text": text,
        "volume": ((p.volume * 50.0).round() as i32).clamp(0, 100),
        "rate": p.speed,
    });
    let c = crate::client(180)?;
    let txt = c
        .post(format!("{base}/AIModel/Fcuntion_SendCopyAudio"))
        .json(&body)
        .send()
        .await
        .context("请求云端克隆配音失败")?
        .text()
        .await
        .context("读取云端克隆返回失败")?;
    let v: serde_json::Value = serde_json::from_str(&txt).unwrap_or(serde_json::Value::Null);
    let code = v.get("code").and_then(|x| x.as_i64()).unwrap_or(-1);
    let url = v
        .get("data")
        .and_then(|d| d.get("audio_urls"))
        .and_then(|a| a.as_array())
        .and_then(|a| a.first())
        .and_then(|x| x.as_str())
        .map(|s| s.to_string());
    let Some(url) = url else {
        bail!(
            "云端克隆配音失败(code={code}): {}",
            v.get("msg")
                .and_then(|x| x.as_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| txt.chars().take(200).collect())
        );
    };
    let bytes = c
        .get(&url)
        .send()
        .await
        .context("下载云端克隆音频失败")?
        .bytes()
        .await
        .context("读取云端克隆音频失败")?
        .to_vec();
    if bytes.len() < 100 {
        bail!("云端克隆返回音频过短（{} 字节）", bytes.len());
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliyun_rate_mapping() {
        let p = AliyunTts {
            access_key_id: String::new(),
            access_key_secret: String::new(),
            appkey: String::new(),
            voice: String::new(),
            speed: 1.42,
            pitch: 1.0,
            volume: 1.0,
        };
        assert_eq!(p.rates(), (420, 0, 50));
        let slow = AliyunTts { speed: 0.2, pitch: 2.0, volume: 3.0, ..p };
        assert_eq!(slow.rates(), (-500, 500, 100));
    }

    #[test]
    fn tencent_rate_mapping() {
        let p = TencentTts {
            secret_id: String::new(),
            secret_key: String::new(),
            voice_type: "101001".into(),
            speed: 1.5,
            volume: 1.0,
            primary_language: 1,
            model_type: 1,
            sample_rate: 24000,
        };
        assert_eq!(p.rates(), (2, 0));
        let fast = TencentTts { speed: 2.0, volume: 2.0, ..p };
        assert_eq!(fast.rates(), (4, 10));
    }

    #[test]
    fn percent_encode_rules() {
        assert_eq!(percent_encode("a b"), "a%20b");
        assert_eq!(percent_encode("a*b~-_.'"), "a%2Ab~-_.%27");
    }
}
