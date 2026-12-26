//! P4 配音的三条实现，按优先级：
//!
//! 1. `synth_segmented`（**当前首选**）：按句子边界把文案聚成约 300 字一段，
//!    段内一句不少地连续合成，8 路并行请求，各段音频按段序直接拼 PCM。
//!    接点数 = 段数 - 1（实测 7 个），远少于逐句合成的 200 多个。
//!    句间停顿交给微软按标点自身的韵律断句，不额外塞 `<break>`：
//!    readaloud 端点会直接拒绝含 `<break>` 的 SSML（返回空音频）。
//!
//! 2. `synth_parallel`（回退）：逐句并发 12 路。时长与原版最接近（每句自带约 0.7s 尾音），
//!    但接点等于句数，且每句都要一次 TLS + WS 握手（固定成本约 1.28s/句）。
//!
//! 3. `synth_blocks` / `synth_oneshot`（**均已证伪，不要接线**）：
//!    * `synth_blocks` 在句子内部按词边界硬切 PCM，切点落在波形非零点会咔哒，拖音被截断，
//!      听感一卡一卡。
//!    * `synth_oneshot` 整段一次请求，但微软单次合成有 10 分钟音频硬上限，
//!      文案稍长就被截断在 600.000s，后半段根本没念。
//!
//! 关键坑：拼 `<break>` 进去之后**不能**再走 `edge_tts_meta`（它内部会 xml_escape，
//! 会把标签转义成普通文字念出来，每处白烧约 0.75s，时长凭空膨胀 25%）。
//! 要插原生 SSML 标签必须走 `edge_tts_meta_ssml`。

use anyhow::{bail, Context, Result};
use sj_ai::{edge_tts, edge_tts_meta, edge_tts_meta_ssml, EdgeTts, WordBoundary};
use sj_media::Segment;
use std::io::Write;
use std::path::{Path, PathBuf};

/// 单块的目标字数（仅 `synth_blocks` 在用；`synth_segmented` 的段长由调用方传入）
const BLOCK_CHARS: usize = 660;
/// 最后一块小于这个字数就并入前一块，避免出现很短的碎块
const MIN_TAIL_CHARS: usize = 180;
/// 句末留一点余音再切，避免把尾音切掉
const TAIL_PAD_SEC: f64 = 0.10;

/// 配音平台统一入口（原版「配音方式」下拉：微软 EdgeTTS / 火山 TTS / 本机 CosyVoice）
///
/// 主流程（task.rs）自己按平台并发合成；短剧导出（`duanju::dub_items`）走这里，
/// 保证「配音管理」里选哪个平台，短剧成片就用哪个平台。
#[derive(Clone)]
pub enum TtsKind {
    Edge(EdgeTts),
    Volcano {
        app_id: String,
        token: String,
        cluster: String,
        /// 火山 2.0 的 X-Api-Key，填了就走 v3 单向流式（与原版一致）
        api_key: String,
        uid: String,
        voice: String,
        speed: f32,
        pitch: f32,
        volume: f32,
    },
    Cosy {
        url: String,
        ref_wav: String,
        prompt: String,
        speed: f32,
    },
    /// 阿里云 NLS（原版「阿里配音」，语音合成 RESTful，mp3/16000）
    Aliyun {
        access_key_id: String,
        access_key_secret: String,
        appkey: String,
        voice: String,
        speed: f32,
        pitch: f32,
        volume: f32,
    },
    /// 腾讯云语音合成（原版「腾讯配音」，TC3 签名 TextToVoice）
    Tencent {
        secret_id: String,
        secret_key: String,
        voice: String,
        speed: f32,
        volume: f32,
    },
    /// 云端阿里克隆（原版「云端阿里克隆」，算力平台 cosyvoice-v3.5-plus）
    CloudClone {
        base: String,
        key: String,
        voice_id: String,
        model_code: String,
        speed: f32,
        volume: f32,
    },
}

impl TtsKind {
    /// 单次合成，返回音频字节（wav/mp3，交给 `finalize_clip_wav` 统一转 24k wav）
    pub async fn synth(&self, text: &str) -> Result<Vec<u8>> {
        match self {
            TtsKind::Edge(p) => edge_tts(p, text).await,
            TtsKind::Volcano {
                app_id,
                token,
                cluster,
                api_key,
                uid,
                voice,
                speed,
                pitch,
                volume,
            } => {
                let p = sj_ai::VolcanoTts {
                    app_id: app_id.clone(),
                    token: token.clone(),
                    cluster: cluster.clone(),
                    api_key: api_key.clone(),
                    uid: uid.clone(),
                    voice_type: voice.clone(),
                    speed: *speed,
                    pitch: *pitch,
                    volume: *volume,
                    encoding: "mp3".into(),
                };
                sj_ai::volcano_tts(&p, text).await
            }
            TtsKind::Cosy {
                url,
                ref_wav,
                prompt,
                speed,
            } => sj_ai::tts(url, text, ref_wav, prompt, *speed).await,
            TtsKind::Aliyun {
                access_key_id,
                access_key_secret,
                appkey,
                voice,
                speed,
                pitch,
                volume,
            } => {
                let p = sj_ai::AliyunTts {
                    access_key_id: access_key_id.clone(),
                    access_key_secret: access_key_secret.clone(),
                    appkey: appkey.clone(),
                    voice: voice.clone(),
                    speed: *speed,
                    pitch: *pitch,
                    volume: *volume,
                };
                sj_ai::aliyun_tts(&p, text).await
            }
            TtsKind::Tencent {
                secret_id,
                secret_key,
                voice,
                speed,
                volume,
            } => {
                let (lang, model, rate) = sj_ai::tencent_voice_meta(voice);
                let p = sj_ai::TencentTts {
                    secret_id: secret_id.clone(),
                    secret_key: secret_key.clone(),
                    voice_type: voice.clone(),
                    speed: *speed,
                    volume: *volume,
                    primary_language: lang,
                    model_type: model,
                    sample_rate: rate,
                };
                sj_ai::tencent_tts(&p, text).await
            }
            TtsKind::CloudClone {
                base,
                key,
                voice_id,
                model_code,
                speed,
                volume,
            } => {
                let p = sj_ai::CloudCloneTts {
                    base: base.clone(),
                    key: key.clone(),
                    voice_id: voice_id.clone(),
                    model_code: model_code.clone(),
                    speed: *speed,
                    volume: *volume,
                };
                sj_ai::cloud_clone_tts(&p, text).await
            }
        }
    }

    /// 平台名（写日志用）
    pub fn name(&self) -> &'static str {
        match self {
            TtsKind::Edge(_) => "微软 EdgeTTS",
            TtsKind::Volcano { .. } => "火山 TTS",
            TtsKind::Cosy { .. } => "CosyVoice",
            TtsKind::Aliyun { .. } => "阿里配音",
            TtsKind::Tencent { .. } => "腾讯配音",
            TtsKind::CloudClone { .. } => "云端阿里克隆",
        }
    }
}

pub struct BlockOutcome {
    pub voice_wav: PathBuf,
    pub segments: Vec<Segment>,
    pub note: String,
    /// 逐段明细，供上层写进任务日志（段号、句数、字数、音频时长、合成耗时）
    pub detail: Vec<String>,
}

fn is_punct(c: char) -> bool {
    matches!(
        c,
        '，' | '。' | '！' | '？' | '；' | '：' | '、' | '“' | '”' | '‘' | '’' | '（' | '）' | '《' | '》'
            | '…' | '—' | '·' | ',' | '.' | '!' | '?' | ';' | ':' | '"' | '\'' | '(' | ')' | '-'
    )
}

/// 会被读出来的字数（排除标点与空白），用于把词边界归并到句子
fn spoken_chars(s: &str) -> usize {
    s.chars().filter(|c| !c.is_whitespace() && !is_punct(*c)).count()
}

/// 解析 RIFF wav 的 data 段
fn wav_pcm(buf: &[u8]) -> Result<Vec<u8>> {
    if buf.len() < 44 || &buf[0..4] != b"RIFF" || &buf[8..12] != b"WAVE" {
        bail!("不是合法 wav 数据（{} 字节）", buf.len());
    }
    let mut pos = 12usize;
    while pos + 8 <= buf.len() {
        let id = &buf[pos..pos + 4];
        let sz = u32::from_le_bytes([buf[pos + 4], buf[pos + 5], buf[pos + 6], buf[pos + 7]]) as usize;
        if id == b"data" {
            let end = (pos + 8 + sz).min(buf.len());
            return Ok(buf[pos + 8..end].to_vec());
        }
        pos += 8 + sz + (sz & 1);
    }
    bail!("wav 缺少 data 段");
}

/// 写 24kHz / 单声道 / 16bit 的 wav（串行回退路径也用它生成句间留白）
pub fn write_wav_24k(path: &Path, pcm: &[u8]) -> Result<()> {
    let data_len = pcm.len() as u32;
    let mut h = Vec::with_capacity(44);
    h.extend_from_slice(b"RIFF");
    h.extend_from_slice(&(36 + data_len).to_le_bytes());
    h.extend_from_slice(b"WAVEfmt ");
    h.extend_from_slice(&16u32.to_le_bytes());
    h.extend_from_slice(&1u16.to_le_bytes()); // PCM
    h.extend_from_slice(&1u16.to_le_bytes()); // mono
    h.extend_from_slice(&24000u32.to_le_bytes());
    h.extend_from_slice(&48000u32.to_le_bytes()); // byte rate = 24000*1*2
    h.extend_from_slice(&2u16.to_le_bytes()); // block align
    h.extend_from_slice(&16u16.to_le_bytes());
    h.extend_from_slice(b"data");
    h.extend_from_slice(&data_len.to_le_bytes());
    let mut f = std::fs::File::create(path).with_context(|| format!("创建 {}", path.display()))?;
    f.write_all(&h)?;
    f.write_all(pcm)?;
    Ok(())
}

/// 把一块的词边界按原文句子归并，返回每句在块内 PCM 的样本区间 [start, end)
fn align_block(lines: &[String], wbs: &[WordBoundary], total_samples: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::with_capacity(lines.len());
    let mut wi = 0usize;
    let mut cur = 0usize;
    for (k, line) in lines.iter().enumerate() {
        let need = spoken_chars(line).max(1);
        let mut acc = 0usize;
        let mut end_sec = 0.0f64;
        while wi < wbs.len() && acc < need {
            acc += spoken_chars(&wbs[wi].text).max(1);
            end_sec = wbs[wi].end_sec();
            wi += 1;
        }
        // 最后一句直接收到音频末尾，避免尾部余音被丢掉
        if k + 1 == lines.len() || wi >= wbs.len() {
            end_sec = total_samples as f64 / 24000.0;
        }
        let cut = (((end_sec + TAIL_PAD_SEC) * 24000.0) as usize).clamp(cur, total_samples);
        out.push((cur, cut));
        cur = cut;
    }
    out
}

/// 按句聚块（不切断句子）
fn split_blocks(lines: &[String]) -> Vec<Vec<usize>> {
    let mut blocks: Vec<Vec<usize>> = Vec::new();
    let mut cur: Vec<usize> = Vec::new();
    let mut acc = 0usize;
    for (i, l) in lines.iter().enumerate() {
        let n = spoken_chars(l);
        if !cur.is_empty() && acc + n > BLOCK_CHARS {
            blocks.push(std::mem::take(&mut cur));
            acc = 0;
        }
        cur.push(i);
        acc += n;
    }
    if !cur.is_empty() {
        let tail_small = acc < MIN_TAIL_CHARS && !blocks.is_empty();
        if tail_small {
            if let Some(last) = blocks.last_mut() {
                last.extend(cur);
            }
        } else {
            blocks.push(cur);
        }
    }
    if blocks.is_empty() && !lines.is_empty() {
        blocks.push((0..lines.len()).collect());
    }
    blocks
}

fn xml_escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&apos;"),
            _ => o.push(c),
        }
    }
    o
}

/// 重建每句时间轴：用词边界的「每句语音时长」累加，再整体校准到音频实际总长。
///
/// 不能用绝对 offset：SSML `<break>` 会拉长音频，而 offset 不一定包含停顿时长，
/// 直接用会出现「后面的句子挤在一起、最后一句覆盖几分钟」。改成按语音时长排，
/// 句间补 gap，最后按总长等比缩放，字幕与音频必然首尾对齐。
fn align_times(lines: &[String], wbs: &[WordBoundary], total_sec: f64, gap_sec: f64) -> Vec<(f64, f64)> {
    let mut durs: Vec<f64> = Vec::with_capacity(lines.len());
    let mut wi = 0usize;
    for line in lines {
        let need = spoken_chars(line).max(1);
        let mut acc = 0usize;
        let mut sum = 0.0f64;
        let mut got = false;
        while wi < wbs.len() && acc < need {
            let w = &wbs[wi];
            sum += (w.end_sec() - w.start_sec()).max(0.0);
            acc += spoken_chars(&w.text).max(1);
            wi += 1;
            got = true;
        }
        if !got || sum < 0.05 {
            sum = sj_core::estimate_seconds(line);
        }
        durs.push(sum);
    }

    let mut rel: Vec<(f64, f64)> = Vec::with_capacity(lines.len());
    let mut cur = 0.0f64;
    for (k, d) in durs.iter().enumerate() {
        rel.push((cur, cur + d));
        cur += d;
        if k + 1 < lines.len() {
            cur += gap_sec;
        }
    }
    let scale = if cur > 1.0 && total_sec > 1.0 { total_sec / cur } else { 1.0 };
    rel.iter().map(|(a, b)| (a * scale, b * scale)).collect()
}

/// 按句聚块（不切断句子）
fn split_blocks_with(lines: &[String], block_chars: usize) -> Vec<Vec<usize>> {
    let limit = block_chars.max(60);
    let mut blocks: Vec<Vec<usize>> = Vec::new();
    let mut cur: Vec<usize> = Vec::new();
    let mut acc = 0usize;
    for (i, l) in lines.iter().enumerate() {
        let n = spoken_chars(l);
        if !cur.is_empty() && acc + n > limit {
            blocks.push(std::mem::take(&mut cur));
            acc = 0;
        }
        cur.push(i);
        acc += n;
    }
    if !cur.is_empty() {
        let tail_small = acc < (limit / 3).max(40) && !blocks.is_empty();
        if tail_small {
            if let Some(last) = blocks.last_mut() {
                last.extend(cur);
            }
        } else {
            blocks.push(cur);
        }
    }
    if blocks.is_empty() && !lines.is_empty() {
        blocks.push((0..lines.len()).collect());
    }
    blocks
}

/// 分段并行整段合成：按句子边界把文案聚成若干段，每段一次请求、段内用 SSML `<break>`
/// 控制句间停顿，段与段之间直接把 PCM 拼起来。
///
/// 与 `synth_blocks` 的本质区别：这里的切点在**句子之间**，每段都是一份完整音频，
/// 段末是服务的自然收尾，拼接不会切断波形；而 `synth_blocks` 是在句子内部按词边界
/// 硬切 PCM，切点落在波形上会咔哒。接点数量等于段数减一，远少于逐句合成的句数。
pub async fn synth_segmented(
    edge: &EdgeTts,
    lines: &[String],
    work: &Path,
    ffmpeg: &Path,
    gap_ms: u32,
    block_chars: usize,
) -> Result<BlockOutcome> {
    /// 段级并发：段数本来就不多，8 路足够且不易触发服务端限流
    const CONCURRENCY: usize = 8;

    if lines.is_empty() {
        bail!("没有可配音的句子");
    }
    let blocks = split_blocks_with(lines, block_chars);
    let n = blocks.len();
    let sem = std::sync::Arc::new(tokio::sync::Semaphore::new(CONCURRENCY));
    let mut handles = Vec::with_capacity(n);
    for (bi, idxs) in blocks.iter().enumerate() {
        let mut text = String::new();
        for (k, &i) in idxs.iter().enumerate() {
            // 段内句间插 break；段末不插，否则接点处会多出一段静音
            if k > 0 && gap_ms > 0 {
                text.push_str(&format!("<break time=\"{}ms\"/>", gap_ms));
            }
            text.push_str(&xml_escape(&lines[i]));
        }
        let edge = edge.clone();
        let sem = sem.clone();
        handles.push(tokio::spawn(async move {
            let _permit = sem.acquire().await.expect("semaphore");
            let t0 = std::time::Instant::now();
            let r = edge_tts_meta_ssml(&edge, &text).await;
            (bi, r, t0.elapsed().as_secs_f64())
        }));
    }
    let mut raws: Vec<Option<(Vec<u8>, Vec<WordBoundary>)>> = (0..n).map(|_| None).collect();
    let mut costs: Vec<f64> = vec![0.0; n];
    for h in handles {
        let (bi, r, cost) = h.await.context("配音任务异常退出")?;
        raws[bi] = Some(r.with_context(|| format!("第 {} 段配音失败", bi + 1))?);
        costs[bi] = cost;
    }

    let mut pcms: Vec<Vec<u8>> = Vec::with_capacity(n);
    for (bi, raw) in raws.iter().enumerate() {
        let (mp3, _) = raw.as_ref().expect("已检查");
        let mp3p = work.join(format!("seg{:02}.mp3", bi));
        tokio::fs::write(&mp3p, mp3).await.with_context(|| format!("写 {}", mp3p.display()))?;
        let wavp = work.join(format!("seg{:02}.wav", bi));
        let r = sj_media::transcode_audio(ffmpeg, &mp3p, &wavp, 24000).await;
        let _ = tokio::fs::remove_file(&mp3p).await;
        r?;
        let buf = std::fs::read(&wavp).with_context(|| format!("读 {}", wavp.display()))?;
        pcms.push(wav_pcm(&buf)?);
    }

    let mut out: Vec<u8> = Vec::new();
    let mut segments: Vec<Segment> = Vec::with_capacity(lines.len());
    let mut cur = 0.0f64;
    let mut detail: Vec<String> = Vec::with_capacity(n);
    for bi in 0..n {
        let pcm = &pcms[bi];
        let total = pcm.len() as f64 / 2.0 / 24000.0;
        let sub: Vec<String> = blocks[bi].iter().map(|&i| lines[i].clone()).collect();
        let wbs = &raws[bi].as_ref().expect("已检查").1;
        let times = align_times(&sub, wbs, total, gap_ms as f64 / 1000.0);
        for (k, &i) in blocks[bi].iter().enumerate() {
            segments.push(Segment {
                start: cur + times[k].0,
                end: cur + times[k].1,
                text: lines[i].clone(),
            });
        }
        let chars: usize = blocks[bi].iter().map(|&i| lines[i].chars().count()).sum();
        let spoken: usize = blocks[bi].iter().map(|&i| spoken_chars(&lines[i])).sum();
        detail.push(format!(
            "分段 {}/{} · {} 句 · {} 字 · 音频 {:.1}s · 合成 {:.1}s · 起音 {:.1}s · 语速 {:.2} 字/秒",
            bi + 1,
            n,
            blocks[bi].len(),
            chars,
            total,
            costs[bi],
            cur,
            if total > 0.1 { spoken as f64 / total } else { 0.0 }
        ));
        out.extend_from_slice(pcm);
        cur += total;
    }
    if out.is_empty() {
        bail!("分段配音没有产出任何音频");
    }
    let voice = work.join("voice.wav");
    write_wav_24k(&voice, &out)?;
    detail.push(format!(
        "配音汇总 · {} 句 · {} 段 · 接点 {} · 音频 {:.1}s · 合计合成 {:.1}s · 并发 {} 路",
        lines.len(),
        n,
        n.saturating_sub(1),
        cur,
        costs.iter().sum::<f64>(),
        CONCURRENCY
    ));
    Ok(BlockOutcome {
        voice_wav: voice,
        segments,
        note: format!(
            "{} 句 · {} 段 · 分段并行合成 · 配音 {:.1}s · 接点 {}",
            lines.len(),
            n,
            cur,
            n.saturating_sub(1)
        ),
        detail,
    })
}

/// 一体配音：整段文本一次合成，音频**不切开**，字幕靠词边界定位。
///
/// 与 `synth_blocks` 的区别：那条路要把整段音频按词边界切成一句一段再拼回去，
/// 切点落在波形非零点会咔哒、拖音被截断，听起来一卡一卡。这条路音频从头到尾
/// 就是服务端一次合成的连续波形，一个接点都没有，只从元数据里读时间戳做字幕。
/// 句间停顿用 SSML `<break>` 显式指定，因此节奏和时长与原版逐句拼接一致。
pub async fn synth_oneshot(
    edge: &EdgeTts,
    lines: &[String],
    work: &Path,
    ffmpeg: &Path,
    gap_ms: u32,
) -> Result<BlockOutcome> {
    if lines.is_empty() {
        bail!("没有可配音的句子");
    }
    let mut text = String::new();
    for (i, l) in lines.iter().enumerate() {
        if i > 0 && gap_ms > 0 {
            text.push_str(&format!("<break time=\"{}ms\"/>", gap_ms));
        }
        text.push_str(&xml_escape(l));
    }
    let (mp3, wbs) = edge_tts_meta_ssml(edge, &text).await.context("整段配音失败")?;
    let mp3p = work.join("oneshot.mp3");
    tokio::fs::write(&mp3p, &mp3).await.with_context(|| format!("写 {}", mp3p.display()))?;
    let wavp = work.join("oneshot.wav");
    let r = sj_media::transcode_audio(ffmpeg, &mp3p, &wavp, 24000).await;
    let _ = tokio::fs::remove_file(&mp3p).await;
    r?;
    let buf = std::fs::read(&wavp).with_context(|| format!("读 {}", wavp.display()))?;
    let pcm = wav_pcm(&buf)?;
    if pcm.is_empty() {
        bail!("整段配音音频为空");
    }
    let total_sec = pcm.len() as f64 / 2.0 / 24000.0;

    let segments: Vec<Segment> = {
        let times = align_times(lines, &wbs, total_sec, gap_ms as f64 / 1000.0);
        lines
            .iter()
            .enumerate()
            .map(|(i, t)| Segment { start: times[i].0, end: times[i].1, text: t.clone() })
            .collect()
    };

    let voice = work.join("voice.wav");
    write_wav_24k(&voice, &pcm)?;
    Ok(BlockOutcome {
        voice_wav: voice,
        segments,
        note: format!("{} 句 · 一体合成 · 配音 {:.1}s · 词边界 {}", lines.len(), total_sec, wbs.len()),
        detail: vec![format!(
            "一体合成 · {} 句 · 音频 {:.1}s · 词边界 {} · 注意：微软单次合成上限 600s，超出会被截断",
            lines.len(),
            total_sec,
            wbs.len()
        )],
    })
}

/// 逐句并发配音：保持原版「每句独立合成」的音质，只把串行请求改成并发。
///
/// 为什么不用整段分块：整段合成后必须按词边界硬切 PCM 再拼回句子，切点落在波形
/// 非零点会咔哒、尾音被截断，对齐失败的句子只能补纯静音，听起来就是「一卡一卡」。
/// 原版之所以连贯，是因为每句都是独立合成、自带自然的头尾静音。
/// 把任意格式的配音音频归一化成 24k 单声道 wav，并裁掉首尾静音（原版 `TrimAudioSilenceAsync`），
/// 返回裁后的真实时长（秒）。逐段配音用它把每段的真实时长交给时间轴（原版同款顺序：
/// 先裁静音，再 GetAudioDuration，最后以真实时长进 CalculateSubSegments）。
pub async fn finalize_clip_wav(ffmpeg: &Path, src: &Path, out: &Path) -> Result<f64> {
    let tmp = out.with_extension("raw24.wav");
    sj_media::transcode_audio(ffmpeg, src, &tmp, 24000).await?;
    let buf = std::fs::read(&tmp).with_context(|| format!("读 {}", tmp.display()))?;
    let _ = std::fs::remove_file(&tmp);
    let pcm = wav_pcm(&buf)?;
    // 原版 silenceremove 阈值 -50dB ≈ 16bit 幅度 104；略放宽到 150 免削气声
    let trimmed = trim_pcm_silence(&pcm, 150);
    if trimmed.is_empty() {
        bail!("配音裁静音后为空");
    }
    write_wav_24k(out, trimmed)?;
    Ok(trimmed.len() as f64 / 2.0 / 24000.0)
}

/// 从原片切一段原声（保留原片对话时播原声），归一成 24k 单声道 wav，
/// 样本数补齐/截断到精确 `dur` 秒 —— 不补齐的话音频比画面短一截，后面每段都会错位。
pub async fn slice_original_audio(
    ffmpeg: &Path,
    input: &Path,
    sta: f64,
    dur: f64,
    out: &Path,
) -> Result<()> {
    let tmp = out.with_extension("slice.wav");
    let o = tokio::process::Command::new(ffmpeg)
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-ss",
            &format!("{sta:.3}"),
            "-t",
            &format!("{dur:.3}"),
            "-i",
        ])
        .arg(input)
        .args(["-vn", "-ac", "1", "-ar", "24000", "-c:a", "pcm_s16le"])
        .arg(&tmp)
        .output()
        .await?;
    if !o.status.success() {
        bail!("切原声失败: {}", String::from_utf8_lossy(&o.stderr).trim());
    }
    let buf = std::fs::read(&tmp).with_context(|| format!("读 {}", tmp.display()))?;
    let _ = std::fs::remove_file(&tmp);
    let mut pcm = wav_pcm(&buf)?;
    let want = ((dur * 24000.0).round() as usize) * 2;
    if pcm.len() > want {
        pcm.truncate(want);
    } else if pcm.len() < want {
        pcm.resize(want, 0);
    }
    write_wav_24k(out, &pcm)?;
    Ok(())
}

/// 写一段纯静音 wav（画面留白段占位，保证配音时间轴与画面时间轴逐样本对齐）
pub fn write_silence_24k(out: &Path, dur: f64) -> Result<()> {
    let n = ((dur.max(0.0) * 24000.0).round() as usize) * 2;
    write_wav_24k(out, &vec![0u8; n])
}

/// 复制一段 24k 单声道 wav 并在末尾补 `pad_sec` 秒静音（原版 `EndPaddingMs` 每句说完的留白），
/// 返回补齐后的总时长（秒）。
pub fn pad_tail_24k(src: &Path, out: &Path, pad_sec: f64) -> Result<f64> {
    let buf = std::fs::read(src).with_context(|| format!("读 {}", src.display()))?;
    let mut pcm = wav_pcm(&buf)?.to_vec();
    let pad_n = ((pad_sec.max(0.0) * 24000.0).round() as usize) * 2;
    pcm.extend(std::iter::repeat_n(0u8, pad_n));
    write_wav_24k(out, &pcm)?;
    Ok(pcm.len() as f64 / 2.0 / 24000.0)
}

/// 裁掉一段 PCM（16bit/24k/单声道）首尾的静音，保留 `KEEP` 余量避免削掉气口。
///
/// 逐句请求微软时，每句返回的音频都自带前导和尾随静音（实测平均每句约 1.3s，
/// 41 句就是 53s）。这些静音既会把配音拉长、又会被算进画面变速比里逼出极端慢放，
/// 所以必须先裁掉，再按原版 `endPaddingMs` 统一补留白。
pub fn trim_pcm_silence(pcm: &[u8], thresh: i16) -> &[u8] {
    const KEEP: usize = 2400; // 100ms，够保住呼吸声和句末尾音
    let n = pcm.len() / 2;
    if n == 0 {
        return pcm;
    }
    let at = |i: usize| -> i16 { i16::from_le_bytes([pcm[i * 2], pcm[i * 2 + 1]]) };
    let mut a = 0usize;
    while a < n && at(a).abs() <= thresh {
        a += 1;
    }
    if a >= n {
        return pcm; // 整段都是静音，原样返回，交给上层补预估时长
    }
    let mut b = n;
    while b > a && at(b - 1).abs() <= thresh {
        b -= 1;
    }
    let a2 = a.saturating_sub(KEEP);
    let b2 = (b + KEEP).min(n);
    &pcm[a2 * 2..b2 * 2]
}

/// 逐句配音：12 路并发，每句独立请求。
pub async fn synth_parallel(
    edge: &EdgeTts,
    lines: &[String],
    work: &Path,
    ffmpeg: &Path,
    pad_ms: u32,
) -> Result<BlockOutcome> {
    /// 并发路数：实测 12 路时服务端无明显限流，再高收益递减
    const CONCURRENCY: usize = 12;
    /// 单句失败重试次数（并发偶尔会被服务端掐断）
    const RETRY: usize = 2;

    if lines.is_empty() {
        bail!("没有可配音的句子");
    }
    let sem = std::sync::Arc::new(tokio::sync::Semaphore::new(CONCURRENCY));
    let mut handles = Vec::with_capacity(lines.len());
    for (i, line) in lines.iter().enumerate() {
        let edge = edge.clone();
        let line = line.clone();
        let work = work.to_path_buf();
        let ffmpeg = ffmpeg.to_path_buf();
        let sem = sem.clone();
        handles.push(tokio::spawn(async move {
            let _permit = sem.acquire().await.expect("semaphore");
            let mut last = String::new();
            for _ in 0..=RETRY {
                match edge_tts(&edge, &line).await {
                    Ok(mp3) => {
                        let mp3p = work.join(format!("v{:04}.mp3", i));
                        let wavp = work.join(format!("v{:04}.wav", i));
                        if tokio::fs::write(&mp3p, &mp3).await.is_err() {
                            last = "写 mp3 失败".into();
                            continue;
                        }
                        let r = sj_media::transcode_audio(&ffmpeg, &mp3p, &wavp, 24000).await;
                        let _ = tokio::fs::remove_file(&mp3p).await;
                        match r {
                            Ok(()) => match std::fs::read(&wavp) {
                                Ok(buf) => match wav_pcm(&buf) {
                                    Ok(pcm) if !pcm.is_empty() => return (i, Ok(pcm)),
                                    Ok(_) => last = "音频为空".into(),
                                    Err(e) => last = format!("{e}"),
                                },
                                Err(e) => last = format!("读 wav 失败：{e}"),
                            },
                            Err(e) => last = format!("{e}"),
                        }
                    }
                    Err(e) => last = format!("{e}"),
                }
            }
            (i, Err(last))
        }));
    }

    let mut got: Vec<Option<Vec<u8>>> = (0..lines.len()).map(|_| None).collect();
    let mut fails: Vec<(usize, String)> = Vec::new();
    for h in handles {
        let (i, r) = h.await.context("配音任务异常退出")?;
        match r {
            Ok(pcm) => got[i] = Some(pcm),
            Err(e) => fails.push((i, e)),
        }
    }
    if !fails.is_empty() {
        fails.sort_by_key(|(i, _)| *i);
        let (i, e) = &fails[0];
        bail!("{} 句配音失败，首个是第 {} 句：{}", fails.len(), i + 1, e);
    }

    // 按原句序拼接 PCM。`pad_ms` 对应原版 `endPaddingMs`：每句说完后再补一段静音，
    // 让这句话在成片里占到「配音+留白」那么长，画面就有余量按接近原速走，不用数倍速划过。
    // 每句是独立合成的完整波形，接点落在句末自然衰减处，补静音不会产生咔哒声。
    let pad_sec = pad_ms as f64 / 1000.0;
    let silence = vec![0u8; ((pad_sec * 24000.0).round() as usize) * 2];
    let mut out: Vec<u8> = Vec::new();
    let mut segments: Vec<Segment> = Vec::with_capacity(lines.len());
    let mut cur_sec = 0.0f64;
    for (i, pcm) in got.iter().enumerate() {
        let pcm = pcm.as_ref().expect("已检查");
        // 先裁掉这句自带的头尾静音，让「句长」等于真正的说话长度；留白只由 pad_ms 统一给
        let pcm = trim_pcm_silence(pcm, 350);
        let dur = pcm.len() as f64 / 2.0 / 24000.0;
        out.extend_from_slice(pcm);
        segments.push(Segment { start: cur_sec, end: cur_sec + dur, text: lines[i].clone() });
        cur_sec += dur;
        if !silence.is_empty() {
            out.extend_from_slice(&silence);
            cur_sec += pad_sec;
        }
    }
    let voice = work.join("voice.wav");
    write_wav_24k(&voice, &out)?;
    Ok(BlockOutcome {
        voice_wav: voice,
        segments,
        note: format!(
            "{} 句 · 并发 {} 路 · 逐句合成 · 留白 {}ms · 配音 {:.1}s",
            lines.len(),
            CONCURRENCY,
            pad_ms,
            cur_sec
        ),
        detail: vec![format!(
            "逐句并发 · {} 句 · 接点 {} · 音频 {:.1}s · 每句后留白 {}ms · 并发 {} 路",
            lines.len(),
            lines.len().saturating_sub(1),
            cur_sec,
            pad_ms,
            CONCURRENCY
        )],
    })
}

/// 整段配音主入口
pub async fn synth_blocks(
    edge: &EdgeTts,
    lines: &[String],
    work: &Path,
    ffmpeg: &Path,
    pad_ms: u32,
) -> Result<BlockOutcome> {
    if lines.is_empty() {
        bail!("没有可配音的句子");
    }
    let blocks = split_blocks(lines);
    let nblocks = blocks.len();

    // 1) 并行请求每块（每块一条独立连接，走正常协议用法，不做同连接复用）
    let mut handles = Vec::with_capacity(nblocks);
    for (bi, idxs) in blocks.iter().enumerate() {
        let text: String = idxs.iter().map(|&i| lines[i].as_str()).collect::<Vec<_>>().join("");
        let edge = edge.clone();
        handles.push(tokio::spawn(async move {
            let r = edge_tts_meta(&edge, &text).await;
            (bi, r)
        }));
    }
    let mut raws: Vec<Option<(Vec<u8>, Vec<WordBoundary>)>> = (0..nblocks).map(|_| None).collect();
    for h in handles {
        let (bi, r) = h.await.context("配音任务异常退出")?;
        match r {
            Ok(v) => raws[bi] = Some(v),
            Err(e) => return Err(e).with_context(|| format!("第 {} 块配音失败", bi + 1)),
        }
    }

    // 2) 逐块转成 24k 单声道 wav 并解析 PCM（块数很少，串行即可，总共几百毫秒）
    let mut pcms: Vec<Vec<u8>> = Vec::with_capacity(nblocks);
    for (bi, raw) in raws.iter().enumerate() {
        let (mp3, _) = raw.as_ref().expect("已检查");
        let mp3p = work.join(format!("blk{:02}.mp3", bi));
        tokio::fs::write(&mp3p, mp3).await.with_context(|| format!("写 {}", mp3p.display()))?;
        let wavp = work.join(format!("blk{:02}.wav", bi));
        sj_media::transcode_audio(ffmpeg, &mp3p, &wavp, 24000).await?;
        let buf = std::fs::read(&wavp).with_context(|| format!("读 {}", wavp.display()))?;
        pcms.push(wav_pcm(&buf)?);
        let _ = tokio::fs::remove_file(&mp3p).await;
    }

    // 3) 逐块对齐到句，按块序拼 PCM，并在每句后补静音
    let pad_samples = ((pad_ms as f64 / 1000.0) * 24000.0).round() as usize;
    let silence = vec![0u8; pad_samples * 2];
    let mut out: Vec<u8> = Vec::new();
    let mut segments: Vec<Segment> = Vec::new();
    let mut cur_sec = 0.0f64;
    let mut filled = 0usize;
    for (bi, idxs) in blocks.iter().enumerate() {
        let pcm = &pcms[bi];
        let total = pcm.len() / 2;
        let sub: Vec<String> = idxs.iter().map(|&i| lines[i].clone()).collect();
        let wbs = &raws[bi].as_ref().expect("已检查").1;
        let spans = align_block(&sub, wbs, total);
        for (k, &i) in idxs.iter().enumerate() {
            let (a, b) = spans[k];
            let (a, b) = (a.min(total), b.min(total));
            let n = b.saturating_sub(a);
            // 音频与时间轴必须同源：切不出音频时补等长静音，绝不只推进时间轴
            let dur = if n > 0 {
                out.extend_from_slice(&pcm[a * 2..b * 2]);
                n as f64 / 24000.0
            } else {
                filled += 1;
                let d = sj_core::estimate_seconds(&lines[i]);
                let m = (d * 24000.0).round().max(2400.0) as usize;
                out.extend(std::iter::repeat_n(0u8, m * 2));
                m as f64 / 24000.0
            };
            segments.push(Segment { start: cur_sec, end: cur_sec + dur, text: lines[i].clone() });
            cur_sec += dur;
            if !silence.is_empty() {
                out.extend_from_slice(&silence);
                cur_sec += pad_ms as f64 / 1000.0;
            }
        }
    }

    if out.is_empty() {
        bail!("整段配音没有产出任何音频");
    }
    let voice = work.join("voice.wav");
    write_wav_24k(&voice, &out)?;

    let note = if filled > 0 {
        format!(
            "{} 句 · {} 块 · 整段合成 · 配音 {:.1}s · {} 句对齐失败按预估补静音",
            lines.len(),
            nblocks,
            cur_sec,
            filled
        )
    } else {
        format!("{} 句 · {} 块 · 整段合成 · 配音 {:.1}s", lines.len(), nblocks, cur_sec)
    };

    Ok(BlockOutcome {
        voice_wav: voice,
        segments,
        note,
        detail: vec!["整段硬切 · 已停用（切点落在波形非零点会咔哒、拖音被截断，听感一卡一卡）".to_string()],
    })
}
