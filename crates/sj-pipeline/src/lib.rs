//! sj-pipeline —— 五段流水线：探测 → 抽音/识别 → 文案 → 配音 → 一次合成 → 出口。
//!
//! 特点：
//!   * 全流程只产生 2 个中间文件（audio.wav / sub.ass），其余在内存流转
//!   * 每段独立计时，写入报告，可对比性能
//!   * 硬件编码失败自动回退 x264，不因编码器问题中断任务
#![recursion_limit = "512"]
// 原版 C# 的若干方法本身就是 8~12 个参数的「上下文长签名」（如 RenderScene / ExportDraft /
// QuChong 系列），这里保持一一对应便于比对本文件与原版，不拆成参数结构体。
#![allow(clippy::too_many_arguments)]

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use sj_media::{ComposeSpec, Encoder, MediaInfo, Segment};

pub mod asr_rec;
pub mod clips;
pub mod cover;
pub mod direct;
pub mod draft_export;
pub mod duanju;
pub mod duanju_parse;
pub mod text_tools;
pub mod lip_sync;
pub mod ff;
pub mod frame_recog;
pub mod huazi;
pub mod jianying_draft;
pub mod products;
pub mod prompts;
pub mod quchong_pages;
pub mod task;
pub mod timeline;
pub mod tools_extra;
pub mod tts_block;
pub mod yingshi;
pub use task::{
    gen_title, highlight_keywords, rewrite_script, run_task, split_lines, write_ass_full, Ctx2,
    ReviewGate, ReviewItem, StageRec2, SubStyle, TaskJob, TaskReport,
};

// ---------------------------------------------------------------- 上报接口

pub trait Reporter: Send + Sync {
    fn stage(&self, job_id: &str, stage: &str, pct: f32);
    fn log(&self, job_id: &str, level: &str, msg: &str);
}

pub struct Silent;
impl Reporter for Silent {
    fn stage(&self, _: &str, _: &str, _: f32) {}
    fn log(&self, _: &str, _: &str, _: &str) {}
}

// ---------------------------------------------------------------- 参数

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct RunOptions {
    pub profile: String,
    pub out_dir: String,
    pub burn_subtitles: bool,
    pub dedup: bool,
    /// 是否用大模型改写文案
    pub rewrite: bool,
    /// 是否重新配音（需要 TTS + 参考音）
    pub voiceover: bool,
    /// 目标宽度，0 表示保持原样
    pub width: u32,
    /// 目标高度，0 表示保持原样
    pub height: u32,
    pub encoder: String,
    pub decode_gpu: bool,
    /// 是否导出剪映草稿
    pub export_jianying: bool,
}

impl Default for RunOptions {
    fn default() -> Self {
        Self {
            profile: "zhichu".into(),
            out_dir: String::new(),
            burn_subtitles: true,
            dedup: true,
            rewrite: false,
            voiceover: false,
            width: 1080,
            height: 1920,
            encoder: "auto".into(),
            decode_gpu: false,
            export_jianying: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StageRec {
    pub name: String,
    pub ms: u128,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Report {
    pub ok: bool,
    pub input: String,
    pub output: String,
    pub total_ms: u128,
    pub stages: Vec<StageRec>,
    pub encoder: String,
    pub error: String,
}

#[derive(Debug, Clone)]
pub struct Tools {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
    pub encoder: Encoder,
}

pub struct Ctx<'a> {
    pub cfg: &'a sj_core::Config,
    pub tools: &'a Tools,
    pub cancel: Arc<AtomicBool>,
    pub reporter: &'a dyn Reporter,
    pub job_id: &'a str,
}

impl<'a> Ctx<'a> {
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }
    fn stage(&self, name: &str, pct: f32) {
        self.reporter.stage(self.job_id, name, pct);
    }
    fn log(&self, level: &str, msg: &str) {
        self.reporter.log(self.job_id, level, msg);
        sj_core::log(level, msg);
    }
}

fn profile_needs_script(profile: &str) -> bool {
    matches!(profile, "duanju" | "yingshi" | "jieshuo")
}

// ---------------------------------------------------------------- 主流程

pub async fn run_one(ctx: &Ctx<'_>, input: &Path, opts: &RunOptions) -> Result<Report> {
    let t_all = Instant::now();
    let mut stages: Vec<StageRec> = Vec::new();
    let mut timed = |name: &str, t: Instant, note: &str| {
        let ms = t.elapsed().as_millis();
        stages.push(StageRec { name: name.into(), ms, note: note.into() });
        ms
    };

    let out_dir = if opts.out_dir.trim().is_empty() {
        PathBuf::from(&ctx.cfg.out_dir)
    } else {
        PathBuf::from(&opts.out_dir)
    };
    tokio::fs::create_dir_all(&out_dir).await.ok();

    let stem = input
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "output".into());
    let stem = sj_core::safe_name(&stem);
    let work = sj_core::work_dir().join(format!("{}-{}", sj_core::timestamp(), stem));
    tokio::fs::create_dir_all(&work).await.ok();

    // ---- P0 探测
    ctx.stage("P0 探测", 0.0);
    let t = Instant::now();
    let info: MediaInfo = sj_media::probe(&ctx.tools.ffprobe, input)?;
    ctx.log("INFO", &format!("探测完成：{} → {}", input.display(), info.brief()));
    timed("P0 探测", t, &info.brief());

    // ---- P1 抽音
    ctx.stage("P1 抽音", 0.0);
    let t = Instant::now();
    let wav = work.join("audio.wav");
    let mut has_audio = info.has_audio;
    if has_audio {
        if let Err(e) = sj_media::extract_audio(&ctx.tools.ffmpeg, input, &wav).await {
            ctx.log("WARN", &format!("抽音失败，转为无字幕流程：{e}"));
            has_audio = false;
        }
    }
    timed("P1 抽音", t, if has_audio { "16k 单声道" } else { "无音轨" });

    // ---- P2 识别
    let mut segments: Vec<Segment> = Vec::new();
    let mut script = String::new();
    let t = Instant::now();
    if has_audio {
        ctx.stage("P2 字幕识别", 0.0);
        match sj_ai::transcribe(&ctx.cfg.whisper_url, &wav).await {
            Ok(asr) if !asr.segments.is_empty() => {
                script = asr.full_text();
                segments = asr.segments;
                ctx.log("INFO", &format!("识别完成：{} 段 / {} 字", segments.len(), script.chars().count()));
            }
            Ok(_) => ctx.log("WARN", "识别结果为空"),
            Err(e) => {
                if profile_needs_script(&opts.profile) {
                    bail!("需要文案，但字幕识别不可用：{e}");
                }
                ctx.log("WARN", &format!("字幕识别不可用，跳过字幕：{e}"));
            }
        }
    }
    timed("P2 字幕识别", t, &format!("{} 段", segments.len()));

    // ---- P3 文案
    ctx.stage("P3 文案", 0.0);
    let t = Instant::now();
    let mut note3 = "使用原字幕文本".to_string();
    if opts.rewrite && !script.is_empty() {
        let system = "你是短视频解说文案编辑。把用户给的原始台词改写成通顺、口语化、有钩子的解说文案，不加任何解释、不加序号、不要 Markdown，只输出文案正文。";
        let user = format!("原始台词：\n{script}\n\n请输出改写后的解说文案。");
        let o = sj_ai::ChatOpts {
            base: ctx.cfg.llm_base.clone(),
            key: ctx.cfg.llm_key.clone(),
            model: ctx.cfg.llm_model.clone(),
            system: system.into(),
            user,
            temperature: 0.7,
        };
        match sj_ai::chat(&o).await {
            Ok(txt) => {
                note3 = format!("改写 {} 字 → {} 字", script.chars().count(), txt.chars().count());
                script = txt;
            }
            Err(e) => {
                if profile_needs_script(&opts.profile) {
                    return Err(e.context("文案改写失败"));
                }
                ctx.log("WARN", &format!("文案改写失败，沿用原文本：{e}"));
            }
        }
    }
    timed("P3 文案", t, &note3);

    // ---- P4 配音
    ctx.stage("P4 配音", 0.0);
    let t = Instant::now();
    let mut voice_wav: Option<PathBuf> = None;
    let mut note4 = "跳过（未开启或未配置参考音）".to_string();
    let tts_ready = opts.voiceover
        && !ctx.cfg.voice_ref_wav.trim().is_empty()
        && Path::new(&ctx.cfg.voice_ref_wav).is_file()
        && !script.trim().is_empty();

    if tts_ready {
        let sentences = sj_ai::split_sentences(&script, 40);
        ctx.log("INFO", &format!("配音 {} 句", sentences.len()));
        let mut parts: Vec<PathBuf> = Vec::new();
        let mut failed = 0usize;
        for (i, s) in sentences.iter().enumerate() {
            if ctx.cancelled() {
                bail!("任务已取消");
            }
            match sj_ai::tts(
                &ctx.cfg.cosyvoice_url,
                s,
                &ctx.cfg.voice_ref_wav,
                &ctx.cfg.voice_prompt_text,
                ctx.cfg.tts_speed,
            )
            .await
            {
                Ok(bytes) => {
                    let p = work.join(format!("v{:03}.wav", i));
                    if tokio::fs::write(&p, &bytes).await.is_ok() {
                        parts.push(p);
                    }
                }
                Err(e) => {
                    failed += 1;
                    ctx.log("WARN", &format!("第 {} 句配音失败：{e}", i + 1));
                }
            }
            ctx.stage("P4 配音", (i as f32 + 1.0) / sentences.len() as f32);
        }
        if !parts.is_empty() {
            let list = work.join("voice_list.txt");
            let mut content = String::new();
            for p in &parts {
                content.push_str(&format!("file '{}'\n", p.to_string_lossy().replace('\\', "/")));
            }
            tokio::fs::write(&list, content).await.ok();
            let out = work.join("voice.wav");
            match sj_media::concat_videos(&ctx.tools.ffmpeg, &list, &out).await {
                Ok(()) => {
                    note4 = format!("{} 句成功 / {} 失败", parts.len(), failed);
                    voice_wav = Some(out);
                }
                Err(e) => ctx.log("WARN", &format!("配音拼接失败：{e}")),
            }
        } else {
            note4 = "全部失败，沿用原音轨".into();
        }
    }
    timed("P4 配音", t, &note4);

    // ---- P5 合成
    ctx.stage("P5 合成", 0.0);
    let t = Instant::now();
    let ass_path = work.join("sub.ass");
    let srt_path = work.join("sub.srt");
    let mut have_subs = false;

    // 有配音时按配音音轨重排时间轴；否则沿用识别时间轴
    if let Some(vw) = &voice_wav {
        if let Ok(vinfo) = sj_media::probe(&ctx.tools.ffprobe, vw) {
            let parts: Vec<PathBuf> = std::fs::read_dir(&work)
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|e| {
                    let n = e.file_name().to_string_lossy().to_string();
                    if n.starts_with('v') && n.ends_with(".wav") && n.len() == 8 {
                        Some(e.path())
                    } else {
                        None
                    }
                })
                .collect();
            if !parts.is_empty() {
                let mut cur = 0.0f64;
                let sentences = sj_ai::split_sentences(&script, 40);
                let mut segs: Vec<Segment> = Vec::new();
                for (i, _p) in parts.iter().enumerate() {
                    let d = vinfo.duration / parts.len() as f64;
                    let text = sentences.get(i).cloned().unwrap_or_default();
                    if !text.is_empty() {
                        segs.push(Segment { start: cur, end: cur + d, text });
                    }
                    cur += d;
                }
                segments = segs;
            }
        }
    }

    if !segments.is_empty() && (opts.burn_subtitles || opts.export_jianying) {
        sj_media::write_ass(&segments, &ass_path, &ctx.cfg.subtitle)?;
        let _ = sj_media::write_srt(&segments, &srt_path);
        have_subs = true;
    }

    let out_name = format!("{}_{}.mp4", stem, sj_core::timestamp());
    let out_path = out_dir.join(&out_name);
    // 画布尺寸：0 表示跟随源视频；否则用配置的目标尺寸（默认 1080x1920）
    let target_w = if opts.width == 0 { info.width } else { opts.width };
    let target_h = if opts.height == 0 { info.height } else { opts.height };

    let spec = ComposeSpec {
        input: input.to_path_buf(),
        audio: voice_wav.clone(),
        ass: if have_subs && opts.burn_subtitles { Some(ass_path.clone()) } else { None },
        output: out_path.clone(),
        encoder: ctx.tools.encoder,
        width: target_w,
        height: target_h,
        decode_gpu: opts.decode_gpu,
        dedup: opts.dedup,
        duration: info.duration,
    };

    let args = sj_media::build_compose_args(&spec);
    let rp = ctx.reporter;
    let job = ctx.job_id;
    let mut last = 0.0f32;
    let r = sj_media::run_ffmpeg(&ctx.tools.ffmpeg, &args, info.duration, |p| {
        if p - last > 0.01 {
            last = p;
            rp.stage(job, "P5 合成", p);
        }
    })
    .await;

    let used_encoder = match r {
        Ok(()) => ctx.tools.encoder,
        Err(e) => {
            ctx.log("WARN", &format!("首次合成失败（{}），回退 x264 重试：{e}", ctx.tools.encoder.name()));
            let mut spec2 = ComposeSpec {
                input: input.to_path_buf(),
                audio: voice_wav.clone(),
                ass: if have_subs && opts.burn_subtitles { Some(ass_path.clone()) } else { None },
                output: out_path.clone(),
                encoder: Encoder::X264,
                width: target_w,
                height: target_h,
                decode_gpu: false,
                dedup: opts.dedup,
                duration: info.duration,
            };
            spec2.decode_gpu = false;
            let args2 = sj_media::build_compose_args(&spec2);
            sj_media::run_ffmpeg(&ctx.tools.ffmpeg, &args2, info.duration, |_p| {}).await?;
            Encoder::X264
        }
    };
    let note5 = format!("{} · 字幕{}", used_encoder.label(), if have_subs { "已烧制" } else { "无" });
    timed("P5 合成", t, &note5);

    // ---- P6 出口
    ctx.stage("P6 出口", 0.0);
    let t = Instant::now();
    let mut note6 = "直出成片".to_string();
    if opts.export_jianying {
        match export_jianying(ctx, &out_path, &segments, voice_wav.as_deref(), info.duration) {
            Ok(p) => note6 = format!("剪映草稿：{}", p.display()),
            Err(e) => note6 = format!("剪映草稿失败：{e}"),
        }
    }
    timed("P6 出口", t, &note6);

    let total = t_all.elapsed().as_millis();
    ctx.stage("完成", 1.0);
    ctx.log("INFO", &format!("完成 {} · 总耗时 {:.1}s", out_path.display(), total as f64 / 1000.0));

    Ok(Report {
        ok: out_path.is_file(),
        input: input.to_string_lossy().to_string(),
        output: out_path.to_string_lossy().to_string(),
        total_ms: total,
        stages,
        encoder: used_encoder.label().to_string(),
        error: String::new(),
    })
}

// ---------------------------------------------------------------- 剪映草稿

fn export_jianying(
    ctx: &Ctx<'_>,
    video: &Path,
    segments: &[Segment],
    audio: Option<&Path>,
    duration: f64,
) -> Result<PathBuf> {
    let root = if ctx.cfg.jianying_dir.trim().is_empty() {
        sj_core::data_dir().join("jianying")
    } else {
        PathBuf::from(&ctx.cfg.jianying_dir)
    };
    let name = format!("速剪Rust_{}", sj_core::timestamp());
    let dir = root.join(&name);
    std::fs::create_dir_all(&dir).context("创建剪映草稿目录失败")?;

    let id = |s: &str| format!("{}-{}", s, sj_core::now_ms());
    let to_u = |sec: f64| (sec * 1_000_000.0).round() as u64;

    let texts: Vec<serde_json::Value> = segments
        .iter()
        .map(|s| {
            serde_json::json!({
                "id": id("text"),
                "type": "text",
                "content": s.text,
                "start": to_u(s.start),
                "end": to_u(s.end),
                "font_size": ctx.cfg.subtitle.size,
            })
        })
        .collect();

    let draft = serde_json::json!({
        "draft_id": id("draft"),
        "draft_name": name,
        "canvas_config": {"width": 1080, "height": 1920, "ratio": "9:16"},
        "duration": to_u(duration),
        "fps": 30,
        "tracks": [
            {"id": id("track-v"), "type": "video", "segments": [{
                "id": id("seg-v"), "material_id": "video-1",
                "target_timerange": {"start": 0, "duration": to_u(duration)},
                "source_timerange": {"start": 0, "duration": to_u(duration)},
            }]},
            {"id": id("track-t"), "type": "text", "segments": texts},
        ],
        "materials": {
            "videos": [{"id": "video-1", "path": video.to_string_lossy(), "type": "video", "duration": to_u(duration)}],
            "audios": audio.map(|a| vec![serde_json::json!({"id":"audio-1","path": a.to_string_lossy(), "type":"audio"})]).unwrap_or_default(),
            "texts": texts_snapshot(segments),
        },
        "generator": "SujianRust",
    });

    let p = dir.join("draft_content.json");
    std::fs::write(&p, serde_json::to_string_pretty(&draft)?).context("写入剪映草稿失败")?;
    Ok(p)
}

fn texts_snapshot(segments: &[Segment]) -> Vec<serde_json::Value> {
    segments
        .iter()
        .map(|s| serde_json::json!({"content": s.text, "start": s.start, "end": s.end}))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_flags() {
        assert!(profile_needs_script("duanju"));
        assert!(!profile_needs_script("zhichu"));
    }

    #[test]
    fn defaults_are_sane() {
        let o = RunOptions::default();
        assert_eq!(o.width, 1080);
        assert_eq!(o.height, 1920);
        assert!(o.burn_subtitles);
    }
}
