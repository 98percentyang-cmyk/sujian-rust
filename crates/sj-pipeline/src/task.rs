//! 任务流水线（对齐原版「任务设置」）：探测 → 抽音/识别 → 文案 → 逐句配音（真实时间轴）→ 字幕/关键词/花字 → 合成 → 封面/标题 → 出口。
//!
//! 与原版一致的关键行为：
//!   * 配音时间轴按每句真实音频时长累加，不平均分配
//!   * 「不保留原片对话」时成片只保留配音轨
//!   * 「是否修改文案」不勾选时只做去重与扫光，不做配音/字幕/关键词/花字/BGM/标题/遮挡
//!   * 字幕按「字幕导出最多字数」逐行切分

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use sj_core::{JianyingCfg, TaskSettings};
use sj_media::{ComposePlan, DedupFlags, Encoder, MaskSpec, MediaInfo, PipSpec, Segment, SweepSpec};

use crate::{Reporter, Tools};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskJob {
    /// duanju | yingshi | quchong_jianying | quchong_zhichu | batch_*
    pub profile: String,
    pub task: TaskSettings,
    pub jianying: JianyingCfg,
    pub encoder: String,
    pub decode_gpu: bool,
    /// 是否导出剪映草稿
    pub export_jianying: bool,
    /// 只做去重/扫光（对应「是否修改文案」不勾选）
    pub dedup_only: bool,
    /// 批量任务的唯一短标记（job id 末段）。批量并发时用于隔离工作目录/成片名/草稿目录，
    /// 避免同一秒启动的两个任务撞同一个目录。
    #[serde(default)]
    pub tag: String,
    /// 成片文件名（批量「批量处理文件名」用），空则用源文件名
    #[serde(default)]
    pub out_name: String,
    /// 火山配音 appid（TaskSettings 里没有，来自 SettingsFile 顶层）
    #[serde(default)]
    pub volcano_tts_app_id: String,
    /// 火山配音 token
    #[serde(default)]
    pub volcano_tts_token: String,
    /// 火山配音 cluster
    #[serde(default)]
    pub volcano_cluster: String,
}

impl TaskJob {
    pub fn new(profile: &str, task: TaskSettings, jy: JianyingCfg) -> Self {
        let dedup_only = !task.use_modify_wenan;
        Self {
            profile: profile.into(),
            task,
            jianying: jy,
            encoder: "auto".into(),
            decode_gpu: false,
            export_jianying: false,
            dedup_only,
            tag: String::new(),
            out_name: String::new(),
            volcano_tts_app_id: String::new(),
            volcano_tts_token: String::new(),
            volcano_cluster: String::new(),
        }
    }

    /// 配音平台规范化为三个内部分支
    pub fn voice_kind(&self) -> &'static str {
        let p = self.task.voice_platform.as_str();
        if p.contains("微软") || p.to_ascii_lowercase().contains("edge") {
            "edge"
        } else if p.contains("火山") {
            "volcano"
        } else {
            "cosyvoice"
        }
    }

    /// 解析方案对应的解说风格（短剧 / 影视 / 口播），用于文案提示词与日志
    pub fn style(&self) -> &'static str {
        let p = self.profile.as_str();
        if p.starts_with("duanju") || p.contains("duanju") {
            "短剧解说"
        } else if p.starts_with("yingshi") || p.contains("yingshi") {
            "影视解说"
        } else {
            "口播解说"
        }
    }

    /// 目录/文件名唯一后缀，如 `_1`；未设置 tag 时为空
    fn tag_suffix(&self) -> String {
        if self.tag.trim().is_empty() {
            String::new()
        } else {
            format!("_{}", sj_core::safe_name(self.tag.trim()))
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StageRec2 {
    pub name: String,
    pub ms: u128,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskReport {
    pub ok: bool,
    pub input: String,
    pub output: String,
    pub covers: Vec<String>,
    pub title: String,
    pub total_ms: u128,
    pub stages: Vec<StageRec2>,
    pub encoder: String,
    pub error: String,
    /// 导出的剪映草稿目录（未导出为空）
    #[serde(default)]
    pub draft: String,
}

pub struct Ctx2<'a> {
    pub cfg: &'a sj_core::Config,
    pub tools: &'a Tools,
    pub cancel: Arc<AtomicBool>,
    pub reporter: &'a dyn Reporter,
    pub job_id: &'a str,
}

impl<'a> Ctx2<'a> {
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }
    /// 阶段边界检查取消位：取消后不再启动下一个阶段，避免白白跑完
    fn check(&self) -> Result<()> {
        if self.cancelled() {
            self.log("WARN", "任务已取消，停止后续阶段");
            anyhow::bail!("任务已取消");
        }
        Ok(())
    }
    fn stage(&self, name: &str, pct: f32) {
        self.reporter.stage(self.job_id, name, pct);
    }
    fn log(&self, level: &str, msg: &str) {
        self.reporter.log(self.job_id, level, msg);
        sj_core::log(level, msg);
    }
}

// ---------------------------------------------------------------- 文案

/// 按原版「字幕导出最多字数」切分整段文案
pub fn split_lines(text: &str, max_chars: usize) -> Vec<String> {
    let max = max_chars.max(4);
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in text.chars() {
        if ch == '\n' {
            if !cur.trim().is_empty() {
                out.push(cur.trim().to_string());
            }
            cur.clear();
            continue;
        }
        cur.push(ch);
        let hard = matches!(ch, '。' | '！' | '？' | '；' | '!' | '?' | ';');
        if hard || cur.chars().count() >= max {
            let t = cur.trim().trim_matches(|c: char| c.is_ascii_punctuation() || c == '，' || c == ',');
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
    if out.is_empty() && !text.trim().is_empty() {
        out.push(text.trim().to_string());
    }
    out
}

/// 文案改写：三档（简单 / 深度 / 不改写）
pub async fn rewrite_script(
    cfg: &sj_core::Config,
    model: &str,
    script: &str,
    mode: &str,
    deep_think: bool,
    lang: &str,
    style: &str,
) -> Result<String> {
    let (system, temp) = match mode {
        "deep" => (
            "你是资深短视频解说编剧。把原始台词重写成有强钩子、有节奏、有信息增量的口播解说稿：开头 3 秒必须抓人，中段推进冲突与悬念，结尾留互动。不要任何解释、序号、Markdown，只输出可直接朗读的正文。",
            0.85,
        ),
        "no_change" => (
            "你是短视频解说文本整理员。只做错别字修正、断句与口播顺滑处理，不得改变原意、不得增删信息、不得改变语气。只输出整理后的正文。",
            0.2,
        ),
        _ => (
            "你是短视频解说文案编辑。把原始台词改写成通顺、口语化、有钩子的解说文案，保留原有信息点与人物关系。不加解释、不加序号、不要 Markdown，只输出文案正文。",
            0.6,
        ),
    };
    let lang_hint = match lang {
        "en" => "\n\nOutput language: English.",
        "ja" => "\n\nOutput language: 日本語。",
        _ => "",
    };
    // 方案即风格：短剧解说、影视解说、口播解说三套口吻
    let style_hint = match style {
        "短剧解说" => "本次任务：短剧解说。人物多、反转密，要说清谁在做什么、为什么，句子短、节奏快，避免书面词。\n",
        "影视解说" => "本次任务：影视解说。按镜头顺序讲清剧情脉络与人物动机，用电影解说腔调，允许适度情绪渲染，但不剧透式罗列。\n",
        _ => "",
    };
    let user = format!(
        "{style_hint}原始台词：\n{script}\n\n{}{}请输出改写后的解说文案。",
        if deep_think { "要求：先在心里完成结构设计（钩子—冲突—反转—收尾），再输出成稿。\n" } else { "" },
        lang_hint
    );
    let o = sj_ai::ChatOpts {
        base: cfg.llm_base.clone(),
        key: cfg.llm_key.clone(),
        model: if model.trim().is_empty() { cfg.llm_model.clone() } else { model.to_string() },
        system: system.into(),
        user,
        temperature: temp,
    };
    sj_ai::chat(&o).await
}

/// 生成标题（改写文案模式的产物：短、带钩子）
pub async fn gen_title(cfg: &sj_core::Config, model: &str, script: &str, from_content: bool) -> Result<String> {
    let system = "你是短视频标题编辑。根据给的解说文案，输出一个 14~22 字的中文标题，必须有悬念或冲突，不要引号、不要标点结尾、不要解释。";
    let user = format!(
        "{}\n\n文案：\n{}",
        if from_content { "严格依据文案内容起标题，不要臆造。" } else { "可以强化冲突感，但不得歪曲内容。" },
        script.chars().take(1200).collect::<String>()
    );
    let o = sj_ai::ChatOpts {
        base: cfg.llm_base.clone(),
        key: cfg.llm_key.clone(),
        model: if model.trim().is_empty() { cfg.llm_model.clone() } else { model.to_string() },
        system: system.into(),
        user,
        temperature: 0.8,
    };
    let t = sj_ai::chat(&o).await?;
    Ok(t.trim().trim_matches(|c: char| c == '"' || c == '“' || c == '”' || c == '。').to_string())
}

// ---------------------------------------------------------------- 字幕（关键词高亮 + 花字）

pub fn hex_to_ass(hex: &str) -> String {
    let h = hex.trim().trim_start_matches('#');
    if h.len() < 6 {
        return "&H00FFFFFF".into();
    }
    let r = &h[0..2];
    let g = &h[2..4];
    let b = &h[4..6];
    format!("&H00{}{}{}", b, g, r).to_uppercase().replace("&H00", "&H00")
}

fn escape_ass(text: &str) -> String {
    text.replace('\\', "＼").replace('{', "（").replace('}', "）").replace('\n', " ")
}

/// 关键词高亮：把命中的关键词包上颜色覆盖标签
pub fn highlight_keywords(line: &str, keywords: &[String], color: &str) -> String {
    if keywords.is_empty() {
        return escape_ass(line);
    }
    let ass_color = hex_to_ass(color);
    let mut s = escape_ass(line);
    for k in keywords {
        let k = k.trim();
        if k.is_empty() {
            continue;
        }
        if let Some(pos) = s.find(k) {
            let end = pos + k.len();
            s = format!(
                "{} {{\\c{}&}}{}{{\\c&H00FFFFFF&}}{}",
                &s[..pos], ass_color, &s[pos..end], &s[end..]
            );
        }
    }
    s
}

pub struct SubStyle {
    pub font: String,
    pub size: u32,
    /// 关键词独立字体（"默认随机" 表示跟随正文字体）
    pub kw_font: String,
    /// 关键词独立字号（0 表示按正文 ×1.06）
    pub kw_size: u32,
    pub text_color: String,
    pub border_color: String,
    pub kw_color: String,
    pub kw_border: String,
    pub play_w: u32,
    pub play_h: u32,
}

/// 写 ASS：正文一轨；关键词轨（可选）与花字轨（可选）
pub fn write_ass_full(
    dir: &Path,
    segments: &[Segment],
    st: &SubStyle,
    keywords: &[String],
    use_keyword: bool,
    use_huazi: bool,
) -> Result<PathBuf> {
    let p = dir.join("sub.ass");
    let bold = -1;
    // 字号按 1080 宽基准换算到实际画布
    let scale = st.play_h as f32 / 1920.0;
    let size = ((st.size as f32) * 4.2 * scale.max(0.4)).round().max(18.0);
    let kw_size = if st.kw_size > 0 {
        ((st.kw_size as f32) * 4.2 * scale.max(0.4)).round().max(18.0)
    } else {
        size * 1.06
    };
    let kw_font = if st.kw_font.trim().is_empty() { st.font.clone() } else { st.kw_font.clone() };
    let hz_size = size * 1.5;
    let mut s = String::new();
    s.push_str("[Script Info]\nScriptType: v4.00+\nWrapStyle: 2\nScaledBorderAndShadow: yes\n");
    s.push_str(&format!("PlayResX: {}\nPlayResY: {}\n\n", st.play_w, st.play_h));
    s.push_str("[V4+ Styles]\n");
    s.push_str("Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n");
    s.push_str(&format!(
        "Style: Default,{},{},{},&H000000FF,{},{},{},0,0,0,100,100,0,0,1,3,1,2,60,60,{},1\n",
        st.font, size as u32, hex_to_ass(&st.text_color), hex_to_ass(&st.border_color),
        hex_to_ass(&st.text_color), bold,
        (st.play_h as f32 * 0.10) as u32
    ));
    s.push_str(&format!(
        "Style: Kw,{},{},{},&H000000FF,{},{},{},0,0,0,100,100,0,0,1,4,1,2,60,60,{},1\n",
        kw_font, kw_size as u32, hex_to_ass(&st.kw_color), hex_to_ass(&st.kw_border),
        hex_to_ass(&st.kw_color), bold,
        (st.play_h as f32 * 0.10) as u32
    ));
    s.push_str(&format!(
        "Style: Huazi,{},{},{},&H000000FF,{},{},{},0,0,0,100,100,0,0,1,5,2,2,60,60,{},1\n\n",
        st.font, hz_size as u32, hex_to_ass(&st.text_color), hex_to_ass(&st.border_color),
        hex_to_ass(&st.text_color), bold,
        (st.play_h as f32 * 0.18) as u32
    ));
    s.push_str("[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n");

    for seg in segments {
        let body = if use_keyword {
            highlight_keywords(&seg.text, keywords, &st.kw_color)
        } else {
            escape_ass(&seg.text)
        };
        s.push_str(&format!(
            "Dialogue: 0,{},{},Default,,0,0,0,,{}\n",
            sj_media::ass_time(seg.start),
            sj_media::ass_time(seg.end),
            body
        ));
        // 花字：核心关键词逐字放大显示（入场缩放动画）
        if use_huazi {
            if let Some(kw) = keywords.iter().find(|k| !k.trim().is_empty() && seg.text.contains(k.as_str())) {
                let d = (seg.end - seg.start).max(0.6);
                s.push_str(&format!(
                    "Dialogue: 1,{},{},Huazi,,0,0,0,,{{\\fscx60\\fscy60\\t(0,180,\\fscx115\\fscy115)\\t(180,320,\\fscx100\\fscy100)}}{}\n",
                    sj_media::ass_time(seg.start),
                    sj_media::ass_time(seg.start + d.min(1.2)),
                    escape_ass(kw)
                ));
            }
        }
    }
    std::fs::write(&p, s).with_context(|| format!("写入字幕失败: {}", p.display()))?;
    Ok(p)
}

// ---------------------------------------------------------------- 主流程

pub async fn run_task(ctx: &Ctx2<'_>, input: &Path, job: &TaskJob) -> Result<TaskReport> {
    let t_all = Instant::now();
    let mut stages: Vec<StageRec2> = Vec::new();
    let mut timed = |name: &str, t: Instant, note: &str| {
        let ms = t.elapsed().as_millis();
        stages.push(StageRec2 { name: name.into(), ms, note: note.into() });
    };
    let task = &job.task;
    let out_dir = if task.output_path.trim().is_empty() {
        PathBuf::from(&ctx.cfg.out_dir)
    } else {
        PathBuf::from(&task.output_path)
    };
    tokio::fs::create_dir_all(&out_dir).await.ok();

    let src_stem = sj_core::safe_name(
        &input.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "output".into()),
    );
    // 批量「批量处理文件名」指定的成片名优先
    let stem = if job.out_name.trim().is_empty() {
        src_stem
    } else {
        sj_core::safe_name(job.out_name.trim())
    };
    let tag = job.tag_suffix();
    let work = sj_core::work_dir().join(format!("{}-{}{}", sj_core::timestamp(), &stem, tag));
    tokio::fs::create_dir_all(&work).await.ok();
    ctx.log(
        "INFO",
        &format!("任务开始：profile={} 风格={} 成片名={} 工作目录={}", job.profile, job.style(), stem, work.display()),
    );

    // ---- P0 探测
    ctx.stage("P0 探测", 0.0);
    ctx.check()?;
    let t = Instant::now();
    let info: MediaInfo = sj_media::probe(&ctx.tools.ffprobe, input)?;
    ctx.log("INFO", &format!("探测：{} → {}", input.display(), info.brief()));
    timed("P0 探测", t, &info.brief());

    // 只做去重/扫光时，跳过一切 AI 步骤
    let mut script = String::new();
    let mut segments: Vec<Segment> = Vec::new();
    // 原片自己的字幕段（时间轴 = 原片时间轴）。P4 之后 `segments` 会被换成配音时间轴，
    // 这一份留作「画面逐句映射」的锚点：新句子按字符位置回落到原片段，取它的 start 当画面起点。
    let mut asr_segs: Vec<Segment> = Vec::new();
    let mut voice_wav: Option<PathBuf> = None;
    let mut bgm_path: Option<PathBuf> = None;
    let mut title = String::new();

    if !job.dedup_only {
        // ---- P1 抽音
        ctx.stage("P1 抽音", 0.0);
        ctx.check()?;
        let t = Instant::now();
        let wav = work.join("audio.wav");
        let mut has_audio = info.has_audio;
        if has_audio {
            if let Err(e) = sj_media::extract_audio(&ctx.tools.ffmpeg, input, &wav).await {
                ctx.log("WARN", &format!("抽音失败：{e}"));
                has_audio = false;
            }
        }
        timed("P1 抽音", t, if has_audio { "16k 单声道" } else { "无音轨" });

        // ---- P2 识别
        if has_audio {
            ctx.stage("P2 字幕识别", 0.0);
            ctx.check()?;
            let t = Instant::now();
            let asr_url = ctx.cfg.asr_url().to_string();
            let engine = if ctx.cfg.asr_engine == "sensevoice" { "SenseVoice" } else { "Whisper" };
            ctx.log("INFO", &format!("字幕识别引擎：{engine}（{asr_url}）"));
            match sj_ai::transcribe(&asr_url, &wav).await {
                Ok(asr) if !asr.segments.is_empty() => {
                    script = asr.full_text();
                    segments = asr.segments;
                    asr_segs = segments.clone();
                    ctx.log("INFO", &format!("识别 {} 段 / {} 字", segments.len(), script.chars().count()));
                }
                Ok(_) => ctx.log("WARN", "识别结果为空"),
                Err(e) => ctx.log("WARN", &format!("字幕识别不可用：{e}")),
            }
            timed("P2 字幕识别", t, &format!("{} 段 · {engine}", segments.len()));
        }

        // ---- P3 文案
        let t = Instant::now();
        let mode = task.rewrite_mode();
        let mut note3 = "沿用原文本".to_string();
        if mode != "off" && !script.is_empty() {
            ctx.stage("P3 文案", 0.0);
            ctx.check()?;
            let model = ctx.cfg.llm_model.clone();
            match rewrite_script(ctx.cfg, &model, &script, mode, task.deep_think, &task.language_code, job.style())
                .await
            {
                Ok(txt) => {
                    note3 = format!("{}：{} 字 → {} 字", mode, script.chars().count(), txt.chars().count());
                    script = txt;
                }
                Err(e) => {
                    if mode == "deep" {
                        return Err(e.context("深度改写失败（该模式要求文案必须生成成功）"));
                    }
                    ctx.log("WARN", &format!("文案改写失败，沿用原文本：{e}"));
                }
            }
        } else if mode == "off" {
            note3 = "不改写文案（原样使用）".into();
        }
        timed("P3 文案", t, &note3);

        // ---- P4 逐句配音
        ctx.stage("P4 配音", 0.0);
        ctx.check()?;
        let t = Instant::now();
        let max_chars = job.jianying.max_chars();
        let lines = split_lines(&script, max_chars);
        let mut note4 = "跳过（无文案或未配置配音）".to_string();
        let kind = job.voice_kind();
        let tts_ready = if lines.is_empty() {
            false
        } else {
            match kind {
                "edge" => true,
                "volcano" => {
                    !job.volcano_tts_app_id.trim().is_empty() && !job.volcano_tts_token.trim().is_empty()
                }
                _ => {
                    !ctx.cfg.voice_ref_wav.trim().is_empty() && Path::new(&ctx.cfg.voice_ref_wav).is_file()
                }
            }
        };
        if tts_ready {
            ctx.log("INFO", &format!("配音方式：{}（{}）", task.voice_platform, task.voice_name));
            let mut parts: Vec<(usize, PathBuf, f64)> = Vec::new();
            let edge = sj_ai::EdgeTts {
                voice: task.voice_code.clone(),
                rate: task.speed.max(0.1),
                pitch: task.pitch,
                volume: task.volume,
            };

            // 微软配音优先走「分段并行合成」：按句子聚成约 300 字一段、段内句间插 <break>、
            // 8 路并行请求，各段音频按段序直接拼 PCM（接点数 = 段数-1），字幕按段内对齐再叠加段偏移。
            // 注意：微软单次合成有 10 分钟音频硬上限（实测截断在 600.000s），整段一次请求不可用，
            // 因此这里是首选而非回退。失败依次回退「逐句并发」→「逐句串行」。
            let mut block_done = false;
            if kind == "edge" {
                // 句间停顿：不再用 SSML <break> 硬塞（readaloud 端点会直接拒绝该 SSML，
                // 返回空音频），改由微软按标点自身的韵律断句，段内停顿天然连贯；
                // 段与段之间只有 7 个接点，落在句末自然停顿处，听不出拼接。
                let gap_ms = if job.jianying.end_padding_ms > 0 { job.jianying.end_padding_ms } else { 0 };
                let mut got = match crate::tts_block::synth_segmented(&edge, &lines, &work, &ctx.tools.ffmpeg, gap_ms, 300).await {
                    Ok(o) => Some(o),
                    Err(e) => {
                        ctx.log("WARN", &format!("分段配音失败，回退逐句并发：{e:#}"));
                        match crate::tts_block::synth_parallel(&edge, &lines, &work, &ctx.tools.ffmpeg).await {
                            Ok(o) => Some(o),
                            Err(e2) => {
                                ctx.log("WARN", &format!("逐句并发失败，回退逐句串行：{e2:#}"));
                                None
                            }
                        }
                    }
                };
                if let Some(o) = got.take() {
                    for d in &o.detail {
                        ctx.log("INFO", d);
                    }
                    segments = o.segments;
                    voice_wav = Some(o.voice_wav);
                    note4 = o.note;
                    block_done = true;
                }
            }

            for (i, line) in lines.iter().enumerate() {
                if block_done {
                    break;
                }
                if ctx.cancelled() {
                    bail!("任务已取消");
                }
                let p = work.join(format!("v{:04}.wav", i));
                let mut ok = false;
                let mut err_msg = String::new();
                match kind {
                    "edge" => {
                        match sj_ai::edge_tts(&edge, line).await {
                            Ok(mp3) => {
                                let mp3p = work.join(format!("v{:04}.mp3", i));
                                if tokio::fs::write(&mp3p, &mp3).await.is_ok() {
                                    match sj_media::transcode_audio(&ctx.tools.ffmpeg, &mp3p, &p, 24000).await {
                                        Ok(()) => ok = true,
                                        Err(e) => err_msg = format!("{e}"),
                                    }
                                }
                                let _ = tokio::fs::remove_file(&mp3p).await;
                            }
                            Err(e) => err_msg = format!("{e}"),
                        }
                    }
                    "volcano" => {
                        let vt = sj_ai::VolcanoTts {
                            app_id: job.volcano_tts_app_id.clone(),
                            token: job.volcano_tts_token.clone(),
                            cluster: if job.volcano_cluster.trim().is_empty() {
                                "volcano_tts".into()
                            } else {
                                job.volcano_cluster.clone()
                            },
                            voice_type: task.voice_code.clone(),
                            speed: task.speed,
                            pitch: task.pitch,
                            volume: task.volume,
                            encoding: "wav".into(),
                        };
                        match sj_ai::volcano_tts(&vt, line).await {
                            Ok(bytes) => {
                                if tokio::fs::write(&p, &bytes).await.is_ok() {
                                    ok = true;
                                }
                            }
                            Err(e) => err_msg = format!("{e}"),
                        }
                    }
                    _ => {
                        match sj_ai::tts(&ctx.cfg.cosyvoice_url, line, &ctx.cfg.voice_ref_wav, &ctx.cfg.voice_prompt_text, task.speed).await {
                            Ok(bytes) => {
                                if tokio::fs::write(&p, &bytes).await.is_ok() {
                                    ok = true;
                                }
                            }
                            Err(e) => err_msg = format!("{e}"),
                        }
                    }
                }
                if ok {
                    // 真实时长：逐句探测，用于精确时间轴
                    let d = sj_media::probe(&ctx.tools.ffprobe, &p).map(|m| m.duration).unwrap_or_else(|_| sj_core::estimate_seconds(line));
                    parts.push((i, p, d));
                } else {
                    // 写盘失败等静默路径也要留痕，否则成片缺句却查不到原因
                    let why = if err_msg.is_empty() { "音频写入磁盘失败".to_string() } else { err_msg };
                    ctx.log("WARN", &format!("第 {} 句配音失败：{why}", i + 1));
                }
                ctx.stage("P4 配音", (i as f32 + 1.0) / lines.len() as f32);
            }
            if block_done {
                // 整段路径已产出 voice.wav 与 segments
            } else if !parts.is_empty() {
                let list = work.join("voice_list.txt");
                let mut c = String::new();
                for (_, p, _) in &parts {
                    c.push_str(&format!("file '{}'\n", p.to_string_lossy().replace('\\', "/")));
                }
                tokio::fs::write(&list, c).await.ok();
                let out = work.join("voice.wav");
                if sj_media::concat_videos(&ctx.tools.ffmpeg, &list, &out).await.is_ok() {
                    // 用真实时长重建时间轴（不再平均分配）
                    let pad = job.jianying.end_padding_ms as f64 / 1000.0;
                    let mut cur = 0.0f64;
                    let mut segs = Vec::new();
                    for (li, _p, d) in parts.iter() {
                        let text = lines.get(*li).cloned().unwrap_or_default();
                        if text.is_empty() {
                            continue;
                        }
                        segs.push(Segment { start: cur, end: cur + *d, text });
                        cur += *d + pad;
                    }
                    segments = segs;
                    voice_wav = Some(out);
                    note4 = format!("{} 句 · 配音 {:.1}s", parts.len(), cur);
                }
            } else {
                note4 = "全部失败，沿用原音轨".into();
            }
        }
        timed("P4 配音", t, &note4);

        // ---- BGM
        if task.use_bgm {
            if let Some(b) = pick_bgm(&ctx.cfg.bgm_dir) {
                bgm_path = Some(b);
            }
        }
    }

    // ---- P5 字幕文件
    let w = if info.width > 0 { info.width } else { 1080 };
    let h = if info.height > 0 { info.height } else { 1920 };
    let st = SubStyle {
        font: sj_media::font_file(&task.sub_font_name),
        size: task.sub_font_size,
        kw_font: sj_media::font_file(&task.kw_font_name),
        kw_size: task.kw_font_size,
        text_color: task.sub_text_color.clone(),
        border_color: task.sub_border_color.clone(),
        kw_color: task.kw_text_color.clone(),
        kw_border: task.kw_border_color.clone(),
        play_w: w,
        play_h: h,
    };
    let ass = if !segments.is_empty() {
        Some(write_ass_full(&work, &segments, &st, &job.jianying.keywords, task.use_keyword && job.jianying.use_keyword, task.use_huazi)?)
    } else {
        None
    };

    // ---- P6 合成
    ctx.stage("P6 合成", 0.0);
    ctx.check()?;
    let t = Instant::now();
    let out_path = out_dir.join(format!("{}_{}{}.mp4", stem, sj_core::timestamp(), tag));
    let enc = sj_media::Encoder::from_name(&job.encoder).unwrap_or(ctx.tools.encoder);
    let pip = if task.use_pip_mask {
        let (sel, x, y, pw, ph) = if task.pip_portrait_has_sel {
            (true, task.pip_portrait_x, task.pip_portrait_y, task.pip_portrait_w, task.pip_portrait_h)
        } else {
            (task.pip_landscape_has_sel, task.pip_landscape_x, task.pip_landscape_y, task.pip_landscape_w, task.pip_landscape_h)
        };
        if sel && pw > 0 && ph > 0 {
            Some(PipSpec { x, y, w: pw, h: ph, feather: task.pip_mask_feather, opacity: task.pip_mask_opacity })
        } else {
            None
        }
    } else {
        None
    };
    let mask = if task.mask_original {
        Some(MaskSpec { x: 0, y: (h as f32 * 0.78) as u32, w, h: (h as f32 * 0.22) as u32, blur: task.mask_blur })
    } else {
        None
    };
    // 配音比画面短时，成片按配音长度封口：-shortest 对 filter_complex 输出不可靠，
    // 实测会留下几十秒没人声的干画面，所以这里算出配音时长显式给 -t。
    let voice_dur = voice_wav.as_ref().and_then(|v| {
        std::fs::metadata(v).ok().map(|m| (m.len().saturating_sub(44)) as f64 / 48000.0)
    });
    // 配音比画面短时按配音长度封口；keep_original 是「保留原片对话」的开关，
    // 与是否裁剪画面无关（默认值 true 曾导致裁剪永远不生效）。
    // 逐句画面映射：把每个配音句对回原片对应的那段画面，按各自「源时长 / 配音时长」变速后
    // 首尾相接（对应原版 ExportJianYing.CalculateSubSegments 的做法）。画面逐句跟着语音走，
    // 成片总长 = 配音总长，不再需要「整片铺完之后把尾巴切掉」那种粗暴封口。
    let timeline = if job.decode_gpu {
        // setpts/fps 是 CPU 滤镜，GPU 解码时帧还在显存里接不上去；宁可退化成整片铺，
        // 也不能让日志说"已逐句映射"而实际没映射（静默不一致比慢更糟）。
        if voice_wav.is_some() {
            ctx.log("WARN", "开启 GPU 解码时不支持逐句画面映射，本片退回整片铺（关闭 GPU 解码即可启用）");
        }
        None
    } else if voice_wav.is_some() && asr_segs.len() >= 2 && segments.len() >= 2 {
        match crate::timeline::build_expr(&asr_segs, &segments, info.duration) {
            Some((expr, n, avg)) => {
                ctx.log(
                    "INFO",
                    &format!(
                        "画面逐句映射：{} 句配音 ↔ {} 段原片字幕 → {} 个变速块，平均 {:.3} 倍速（原片 {:.2}s → 成片 {:.2}s）",
                        segments.len(),
                        asr_segs.len(),
                        n,
                        avg,
                        info.duration,
                        voice_dur.unwrap_or(0.0)
                    ),
                );
                ctx.log(
                    "INFO",
                    &format!("映射表达式 {} 字符（ffmpeg 解析上限实测 90 块，超了会退化成聚类后的大段）", expr.len()),
                );
                Some(expr)
            }
            None => {
                ctx.log("WARN", "画面逐句映射不可用（对齐块不足 2 个），本片退回整片铺");
                None
            }
        }
    } else {
        None
    };
    let cut_at = match voice_dur {
        Some(d) if d > 0.5 && d < info.duration - 0.05 => Some(d),
        _ => None,
    };
    match (&timeline, cut_at) {
        (Some(_), _) => ctx.log(
            "INFO",
            "画面收尾：逐句映射后画面长度由配音决定，末帧与最后一句配音同时结束（不再整体裁尾）",
        ),
        (None, Some(t)) => ctx.log(
            "INFO",
            &format!(
                "画面封口：原片 {:.2}s → 按配音 {:.2}s 裁剪（差 {:.2}s），末帧随配音结束，不留无人声画面",
                info.duration,
                t,
                info.duration - t
            ),
        ),
        (None, None) => ctx.log(
            "INFO",
            &format!("画面不裁剪：原片 {:.2}s，配音 {:.2}s（配音不短于画面）", info.duration, voice_dur.unwrap_or(0.0)),
        ),
    }
    let plan = ComposePlan {
        input: input.to_path_buf(),
        voice: voice_wav.clone(),
        bgm: bgm_path.clone(),
        ass: if job.dedup_only { None } else { ass.clone() },
        output: out_path.clone(),
        encoder: enc,
        width: w,
        height: h,
        decode_gpu: job.decode_gpu,
        // 总开关 use_dedup 必须生效：关掉就一点画面都不动
        dedup: {
            let dv = task.dedup_visual();
            DedupFlags {
                scale: dv && task.dedup_scale,
                rotate: dv && task.dedup_rotate,
                flip: dv && task.dedup_flip,
                brightness: dv && task.dedup_brightness,
                contrast: dv && task.dedup_contrast,
                sharpen: dv && task.dedup_sharpen,
            }
        },
        sweep: if task.use_sweep_light {
            Some(SweepSpec { transparency: task.sweep_transparency, speed: task.sweep_speed, width: task.sweep_width })
        } else {
            None
        },
        pip,
        mask,
        voice_volume: task.voice_volume,
        bgm_volume: task.bgm_volume,
        duration: info.duration,
        trim_to_audio: voice_wav.is_some() && !task.keep_original,
        cut_at,
        timeline: timeline.clone(),
        fps: info.fps,
    };
    let args = sj_media::build_plan_args(&plan);
    let rp = ctx.reporter;
    let jid = ctx.job_id;
    let mut last = 0.0f32;
    let r = sj_media::run_ffmpeg(&ctx.tools.ffmpeg, &args, cut_at.unwrap_or(info.duration), |p| {
        if p - last > 0.01 {
            last = p;
            rp.stage(jid, "P6 合成", p);
        }
    })
    .await;
    let used = match r {
        Ok(()) => enc,
        Err(e) => {
            ctx.log("WARN", &format!("{} 合成失败，回退 x264：{e}", enc.name()));
            let mut p2 = ComposePlan {
                input: input.to_path_buf(),
                voice: voice_wav.clone(),
                bgm: bgm_path.clone(),
                ass: if job.dedup_only { None } else { ass.clone() },
                output: out_path.clone(),
                encoder: Encoder::X264,
                width: w,
                height: h,
                decode_gpu: false,
                dedup: {
                    let dv = task.dedup_visual();
                    DedupFlags { scale: dv && task.dedup_scale, rotate: dv && task.dedup_rotate, flip: dv && task.dedup_flip, brightness: dv && task.dedup_brightness, contrast: dv && task.dedup_contrast, sharpen: dv && task.dedup_sharpen }
                },
                sweep: if task.use_sweep_light { Some(SweepSpec { transparency: task.sweep_transparency, speed: task.sweep_speed, width: task.sweep_width }) } else { None },
                pip,
                mask,
                voice_volume: task.voice_volume,
                bgm_volume: task.bgm_volume,
                duration: info.duration,
                trim_to_audio: voice_wav.is_some() && !task.keep_original,
                cut_at,
                timeline: timeline.clone(),
                fps: info.fps,
            };
            p2.decode_gpu = false;
            let a2 = sj_media::build_plan_args(&p2);
            sj_media::run_ffmpeg(&ctx.tools.ffmpeg, &a2, cut_at.unwrap_or(info.duration), |_| {}).await?;
            Encoder::X264
        }
    };
    timed("P6 合成", t, &format!("{} · {}", used.label(), if ass.is_some() { "字幕已烧制" } else { "无字幕" }));

    // ---- P7 标题 + 封面
    let mut covers: Vec<String> = Vec::new();
    if !job.dedup_only && (task.auto_title || task.auto_cover) {
        ctx.stage("P7 标题封面", 0.0);
        ctx.check()?;
        let t = Instant::now();
        if task.auto_title && !script.is_empty() {
            match gen_title(ctx.cfg, &ctx.cfg.llm_model, &script, task.title_from_content).await {
                Ok(t2) if !t2.is_empty() => title = t2,
                Ok(_) => {
                    title = script.chars().take(20).collect();
                    ctx.log("WARN", "标题模型返回空，已用文案前 20 字代替");
                }
                Err(e) => {
                    title = script.chars().take(20).collect();
                    ctx.log("WARN", &format!("生成标题失败，已用文案前 20 字代替：{e}"));
                }
            }
        }
        let frame = work.join("cover_frame.jpg");
        let frame_ok = sj_media::extract_frame(&ctx.tools.ffmpeg, input, 1.0, &frame).await.is_ok();

        // 封面比例：任务队列要求每条视频都有横版 + 竖版两张，所以这两档始终生成，其余按设置
        let mut ratios: Vec<String> = task.cover_ratios().iter().map(|s| s.to_string()).collect();
        for need in ["16:9", "9:16"] {
            if !ratios.iter().any(|r| r == need) {
                ratios.push(need.to_string());
            }
        }

        // AI 封面：首帧参考+标题AI生成 / 根据标题AI生成
        if task.auto_cover && (task.cover_ai || task.cover_title_only_ai) {
            let use_ref = task.cover_ai && !task.cover_title_only_ai;
            ctx.stage("P7 标题封面", 0.05);
            match ai_make_covers(
                ctx,
                &script,
                &title,
                &frame,
                frame_ok,
                use_ref,
                &ratios,
                &out_dir,
                &stem,
                &mut covers,
            )
            .await
            {
                Ok(t2) => {
                    if title.is_empty() && !t2.is_empty() {
                        title = t2.clone();
                    }
                }
                Err(e) => ctx.log(
                    "WARN",
                    &format!("AI 封面失败，回退首帧+规则标题版式：{e}"),
                ),
            }
        }

        // 首帧底图版式（AI 未开、或 AI 失败时兜底）
        if task.auto_cover && covers.is_empty() {
            if frame_ok {
                // 封面只出一行标题：多行样式共用同一句标题会重复三遍（旧版就是这个 bug）
                let head = task.cover_title_line_settings.first().cloned();
                let lines: Vec<sj_media::CoverText> = match head {
                    Some(l) => vec![sj_media::CoverText {
                        text: if title.is_empty() { stem.clone() } else { title.clone() },
                        font: l.font_name.clone(),
                        size: 0,
                        color: l.text_color.clone(),
                        border: l.border_color.clone(),
                        bg: l.bg_color.clone(),
                    }],
                    None => Vec::new(),
                };
                // 任务队列要求每条视频都有横版 + 竖版两张封面，所以这两档始终生成，其余比例按设置
                for ratio in &ratios {
                    let out = out_dir.join(format!("{}_封面_{}.jpg", stem, ratio.replace(':', "x")));
                    if sj_media::make_cover(&ctx.tools.ffmpeg, &frame, &out, ratio, &lines, &work).await.is_ok() {
                        covers.push(out.to_string_lossy().to_string());
                    } else {
                        ctx.log("WARN", &format!("封面 {ratio} 生成失败"));
                    }
                }
            }
        }
        timed("P7 标题封面", t, &format!("标题 {} · 封面 {} 张", if title.is_empty() { "无" } else { "已生成" }, covers.len()));
    }

    // ---- P8 剪映草稿
    let mut draft_path = String::new();
    if job.export_jianying && !job.dedup_only {
        ctx.stage("P8 剪映草稿", 0.0);
        ctx.check()?;
        let t = Instant::now();
        match export_draft(ctx, job, &out_path, &segments, voice_wav.as_deref(), &title, info.duration) {
            Ok(p) => {
                draft_path = p.to_string_lossy().to_string();
                timed("P8 剪映草稿", t, &format!("{}", p.display()))
            }
            Err(e) => {
                ctx.log("WARN", &format!("剪映草稿失败：{e}"));
                timed("P8 剪映草稿", t, "失败");
            }
        }
    }

    let total = t_all.elapsed().as_millis();
    ctx.stage("完成", 1.0);
    ctx.log("INFO", &format!("完成 {} · {:.1}s", out_path.display(), total as f64 / 1000.0));
    Ok(TaskReport {
        ok: out_path.is_file(),
        input: input.to_string_lossy().to_string(),
        output: out_path.to_string_lossy().to_string(),
        covers,
        title,
        total_ms: total,
        stages,
        encoder: used.label().into(),
        error: String::new(),
        draft: draft_path,
    })
}

fn pick_bgm(dir: &str) -> Option<PathBuf> {
    let d = if dir.trim().is_empty() {
        sj_core::data_dir().join("bgm")
    } else {
        PathBuf::from(dir)
    };
    let mut list: Vec<PathBuf> = std::fs::read_dir(&d)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .map(|x| matches!(x.to_string_lossy().to_lowercase().as_str(), "mp3" | "wav" | "m4a" | "aac" | "flac"))
                .unwrap_or(false)
        })
        .collect();
    list.sort();
    // 小于 10 秒的曲子不用（与原版一致）
    list.into_iter().find(|p| {
        std::fs::metadata(p).map(|m| m.len() > 60_000).unwrap_or(false)
    })
}

// ---------------------------------------------------------------- 剪映草稿（真实结构）

fn export_draft(
    ctx: &Ctx2<'_>,
    job: &TaskJob,
    video: &Path,
    segments: &[Segment],
    voice: Option<&Path>,
    title: &str,
    duration: f64,
) -> Result<PathBuf> {
    let root = if job.jianying.jianying_dir.trim().is_empty() {
        sj_core::data_dir().join("jianying")
    } else {
        PathBuf::from(&job.jianying.jianying_dir)
    };
    // 草稿名带成片名 + 唯一后缀，批量并发时不会互相覆盖同一目录
    let tag = job.tag_suffix();
    let base = if !job.out_name.trim().is_empty() {
        sj_core::safe_name(job.out_name.trim())
    } else if !title.trim().is_empty() {
        sj_core::safe_name(title)
    } else {
        "速剪".to_string()
    };
    let name = format!("{}_{}{}", base, sj_core::timestamp(), tag);
    let dir = root.join(&name);
    std::fs::create_dir_all(&dir).context("创建剪映草稿目录失败")?;

    let us = |s: f64| (s * 1_000_000.0).round() as u64;
    let dur = us(duration.max(0.1));
    let uuid_like = |seed: u64| format!("{:08X}-{:04X}-{:04X}-{:04X}-{:012X}", seed & 0xFFFF_FFFF, (seed >> 32) & 0xFFFF, (seed >> 16) & 0xFFFF, seed & 0xFFFF, seed);

    let mut texts = Vec::new();
    for s in segments {
        let tid = uuid_like(sj_core::now_ms() as u64 + (s.start * 1000.0) as u64);
        texts.push(serde_json::json!({
            "id": tid,
            "type": "text",
            "content": s.text,
            "start": us(s.start),
            "end": us(s.end),
        }));
    }

    let draft = serde_json::json!({
        "draft_id": uuid_like(sj_core::now_ms() as u64),
        "draft_name": name,
        "draft_fold_path": dir.to_string_lossy(),
        "canvas_config": {"width": 1080, "height": 1920, "ratio": "9:16"},
        "duration": dur,
        "fps": 30,
        "version": 360000,
        "new_version": "6.2.0",
        "tracks": [
            {"id": "track-video", "type": "video", "attribute": 0, "segments": [{
                "id": "seg-video-1",
                "material_id": "mat-video-1",
                "target_timerange": {"start": 0, "duration": dur},
                "source_timerange": {"start": 0, "duration": dur},
                "speed": 1.0,
                "volume": 1.0,
            }]},
            {"id": "track-audio", "type": "audio", "attribute": 0, "segments":
                voice.map(|_| vec![serde_json::json!({
                    "id": "seg-audio-1",
                    "material_id": "mat-audio-1",
                    "target_timerange": {"start": 0, "duration": dur},
                    "source_timerange": {"start": 0, "duration": dur},
                    "volume": job.task.voice_volume,
                })]).unwrap_or_default()
            },
            {"id": "track-text", "type": "text", "attribute": 0, "segments": texts},
        ],
        "materials": {
            "videos": [{"id": "mat-video-1", "path": video.to_string_lossy(), "type": "video", "duration": dur, "width": 1080, "height": 1920}],
            "audios": voice.map(|a| vec![serde_json::json!({
                "id": "mat-audio-1", "path": a.to_string_lossy(), "type": "extract_music", "duration": dur
            })]).unwrap_or_default(),
            "texts": segments.iter().map(|s| serde_json::json!({
                "content": s.text,
                "font_name": job.jianying.sub_font.clone().unwrap_or_else(|| "默认".into()),
                "font_size": job.jianying.sub_font_size,
                "text_color": job.jianying.sub_text_color,
                "border_color": job.jianying.sub_border_color,
            })).collect::<Vec<_>>(),
        },
        // 草稿包装模板参数（原版「配置剪映导出设置模板」）
        "sujian_packaging": {
            "use_packaging": job.jianying.use_packaging,
            "sub_max_chars": job.jianying.sub_max_chars,
            "use_bgm": job.jianying.use_bgm,
            "bgm_volume_db": job.jianying.bgm_volume_db,
            "use_keyword": job.jianying.use_keyword,
            "use_huazi": job.jianying.use_huazi,
        },
        "generator": "sujian-rust",
    });

    std::fs::write(dir.join("draft_content.json"), serde_json::to_string_pretty(&draft)?)
        .context("写入 draft_content.json 失败")?;
    std::fs::write(
        dir.join("draft_meta_info.json"),
        serde_json::to_string_pretty(&serde_json::json!({
            "draft_name": name,
            "draft_fold_path": dir.to_string_lossy(),
            "draft_duration": duration,
            "draft_timeline_materials_size": std::fs::metadata(video).map(|m| m.len()).unwrap_or(0),
        }))?,
    )?;
    // 素材引用清单，剪映打开时会按此寻址
    std::fs::write(
        dir.join("sujian_materials.json"),
        serde_json::to_string_pretty(&serde_json::json!({
            "video": video.to_string_lossy(),
            "voice": voice.map(|v| v.to_string_lossy().to_string()),
            "subtitle_count": segments.len(),
        }))?,
    )?;
    Ok(dir)
}

/// AI 封面：文案模型出「文案包」→ 生图模型出 9:16 与 16:9 两张带设计的封面。
/// 返回文案包主标题（可能为空），供标题为空时回填。
#[allow(clippy::too_many_arguments)]
async fn ai_make_covers(
    ctx: &Ctx2<'_>,
    script: &str,
    title: &str,
    frame: &Path,
    frame_ok: bool,
    use_ref: bool,
    ratios: &[String],
    out_dir: &Path,
    stem: &str,
    covers: &mut Vec<String>,
) -> Result<String> {
    if ctx.cfg.llm_base.trim().is_empty() || ctx.cfg.llm_key.trim().is_empty() {
        bail!("未配置接口地址或 API Key（AI 模型配置页）");
    }
    if script.trim().is_empty() && title.trim().is_empty() {
        bail!("没有文案也没有标题，无法生成封面文案");
    }

    // 1) 文案包
    let (system, user) = crate::cover::copy_prompt(script, title, "");
    let o = sj_ai::ChatOpts {
        base: ctx.cfg.llm_base.clone(),
        key: ctx.cfg.llm_key.clone(),
        model: ctx.cfg.llm_model.clone(),
        system,
        user,
        temperature: 0.85,
    };
    let copy = crate::cover::sanitize(sj_ai::cover_copy(&o).await.context("封面文案包生成失败")?);
    if copy.title.is_empty() {
        bail!("封面文案包缺少主标题");
    }
    ctx.log(
        "INFO",
        &format!("封面文案：[{}] 主「{}」副「{}」", copy.genre, copy.title, copy.sub),
    );

    // 2) 首帧参考（仅「首帧参考+标题AI生成」模式）
    let ref_url = if use_ref && frame_ok {
        std::fs::read(frame).ok().map(|b| sj_ai::data_url_jpeg(&b))
    } else {
        None
    };

    let model = if ctx.cfg.cover_image_model.trim().is_empty() {
        "doubao-seedream-5-5-261028".to_string()
    } else {
        ctx.cfg.cover_image_model.trim().to_string()
    };
    let size_v = if ctx.cfg.cover_image_size_v.trim().is_empty() {
        "1080x1920".to_string()
    } else {
        ctx.cfg.cover_image_size_v.trim().to_string()
    };
    let size_h = if ctx.cfg.cover_image_size_h.trim().is_empty() {
        "1920x1080".to_string()
    } else {
        ctx.cfg.cover_image_size_h.trim().to_string()
    };
    let size_of = |ratio: &str| -> String {
        match ratio {
            "9:16" => size_v.clone(),
            "16:9" => size_h.clone(),
            "1:1" => "1080x1080".to_string(),
            "4:3" => "1440x1080".to_string(),
            "3:4" => "1080x1440".to_string(),
            _ => size_h.clone(),
        }
    };

    // 3) 逐比例出图（竖版在前：任务队列首行先放封面）
    let mut order: Vec<String> = ratios.to_vec();
    order.sort_by_key(|r| if r == "9:16" { 0 } else if r == "16:9" { 1 } else { 2 });
    let total = order.len().max(1) as f32;
    let mut ok_cnt = 0usize;
    for (idx, ratio) in order.iter().enumerate() {
        ctx.check()?;
        let size = size_of(ratio);
        let prompt = crate::cover::build_prompt(&copy, ratio, ref_url.is_some());
        let io = sj_ai::ImageOpts {
            base: ctx.cfg.llm_base.clone(),
            key: ctx.cfg.llm_key.clone(),
            model: model.clone(),
            prompt,
            size: size.clone(),
            ref_data_url: ref_url.clone(),
        };
        match sj_ai::gen_image(&io).await {
            Ok(out) => {
                let p = out_dir.join(format!("{}_封面_{}.jpg", stem, ratio.replace(':', "x")));
                if let Err(e) = tokio::fs::write(&p, &out.bytes).await {
                    ctx.log("WARN", &format!("封面 {ratio} 写盘失败：{e}"));
                    continue;
                }
                ok_cnt += 1;
                ctx.log(
                    "INFO",
                    &format!("封面 {ratio} 完成 {} · {}B · {}ms", size, out.bytes.len(), out.ms),
                );
                covers.push(p.to_string_lossy().to_string());
            }
            Err(e) => ctx.log("WARN", &format!("封面 {ratio} 生图失败：{e}")),
        }
        ctx.stage("P7 标题封面", 0.05 + 0.85 * (idx as f32 + 1.0) / total);
    }

    if ok_cnt == 0 {
        bail!("所有比例的 AI 封面都生成失败");
    }
    Ok(copy.title)
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_respects_max_chars() {
        let v = split_lines("第一句话说完。第二句稍微长一点点内容在这里！第三句", 16);
        assert!(v.len() >= 3);
        assert!(v.iter().all(|x| x.chars().count() <= 17));
    }

    #[test]
    fn split_keeps_short_text() {
        let v = split_lines("短文本", 16);
        assert_eq!(v, vec!["短文本"]);
    }

    #[test]
    fn hex_converts_bgr() {
        assert_eq!(hex_to_ass("#FFFFFF"), "&H00FFFFFF");
        assert_eq!(hex_to_ass("#FFD400"), "&H0000D4FF");
    }

    #[test]
    fn keyword_highlight_wraps() {
        let s = highlight_keywords("他说这不可能", &["不可能".to_string()], "#FFD400");
        assert!(s.contains("\\c&H0000D4FF&"));
        assert!(s.contains("不可能"));
    }

    #[test]
    fn profile_drives_style() {
        let mut t = TaskSettings::default();
        t.use_modify_wenan = true;
        let mut j = TaskJob::new("duanju", t.clone(), JianyingCfg::default());
        assert_eq!(j.style(), "短剧解说");
        j.profile = "yingshi".into();
        assert_eq!(j.style(), "影视解说");
        j.profile = "batch_jianying".into();
        assert_eq!(j.style(), "口播解说");
    }

    #[test]
    fn tag_and_out_name_isolate_batch() {
        let mut t = TaskSettings::default();
        t.use_modify_wenan = true;
        let mut j = TaskJob::new("batch_zhichu", t, JianyingCfg::default());
        assert_eq!(j.tag_suffix(), "");
        j.tag = "3".into();
        assert_eq!(j.tag_suffix(), "_3");
        j.out_name = "  自定义名  ".into();
        assert!(!j.out_name.trim().is_empty());
    }

    #[test]
    fn ass_has_three_styles() {
        let segs = vec![Segment { start: 0.0, end: 1.0, text: "测试一句话".into() }];
        let st = SubStyle {
            font: "msyh".into(), size: 12, kw_font: String::new(), kw_size: 14,
            text_color: "#FFFFFF".into(),
            border_color: "#000000".into(), kw_color: "#FFD400".into(), kw_border: "#000000".into(),
            play_w: 1080, play_h: 1920,
        };
        let dir = std::env::temp_dir().join("sj_ass_test");
        std::fs::create_dir_all(&dir).unwrap();
        let p = write_ass_full(&dir, &segs, &st, &["测试".to_string()], true, true).unwrap();
        let t = std::fs::read_to_string(p).unwrap();
        assert!(t.contains("Style: Default"));
        assert!(t.contains("Style: Kw"));
        assert!(t.contains("Style: Huazi"));
        assert!(t.contains("Dialogue: 1,"));
    }
}
