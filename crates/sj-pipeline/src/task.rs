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
    /// 火山豆包语音 2.0 的 X-Api-Key（原版 Config/huoshan.txt 的 ApiKey）
    #[serde(default)]
    pub volcano_tts_api_key: String,
    /// 火山豆包语音 2.0 的 user.uid（原版 huoshan_U_id）
    #[serde(default)]
    pub volcano_tts_uid: String,
    /// AI 模型槽位（原版「AI 模型分配」页：分析剧情/生成文案/匹配画面/改写分析 等各自可指定模型）
    #[serde(default)]
    pub models: sj_core::settings::AiModels,
    /// 预识别字幕（批量页逐任务「识别字幕」/ 导入 SRT JSON 得到，空则走缓存或自动识别）
    #[serde(default)]
    pub srt_json: String,
    /// 字幕提取方式 local | volcano（来自 SettingsFile.top-level subtitle_source）
    #[serde(default)]
    pub subtitle_source: String,
    /// 火山字幕识别 ApiKey / ResourceId
    #[serde(default)]
    pub zimu_api_key: String,
    #[serde(default)]
    pub zimu_resource_id: String,
    /// 算力平台 Key（火山字幕识别上传音频用，原版 Tools.GetAIKey）
    #[serde(default)]
    pub upload_key: String,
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
            volcano_tts_api_key: String::new(),
            volcano_tts_uid: String::new(),
            models: Default::default(),
            srt_json: String::new(),
            subtitle_source: "local".into(),
            zimu_api_key: String::new(),
            zimu_resource_id: String::new(),
            upload_key: String::new(),
        }
    }

    /// 取模型槽位：槽位为空则回退全局默认模型
    pub fn model_for(&self, slot: &str) -> Option<String> {
        let m = match slot {
            "plot" => self.models.plot.model.trim(),
            "script" => self.models.script.model.trim(),
            "match_shot" => self.models.match_shot.model.trim(),
            "find_shot" => self.models.find_shot.model.trim(),
            "huazi_sfx" => self.models.huazi_sfx.model.trim(),
            "rewrite_analysis" => self.models.rewrite_analysis.model.trim(),
            "search_bg" => self.models.search_bg.model.trim(),
            "translate" => self.models.translate.model.trim(),
            "video_analysis" => self.models.video_analysis.model.trim(),
            _ => "",
        };
        if m.is_empty() {
            None
        } else {
            Some(m.to_string())
        }
    }

    /// 配音平台规范化为内部分支：微软/edge → "edge"，火山 → "volcano"，CosyVoice/声音克隆 → "cosyvoice"。
    /// 其它平台（阿里云/腾讯云/百度等尚未接入）返回 None，调用方必须明确报错，不能静默错配到别的引擎。
    pub fn voice_kind(&self) -> Option<&'static str> {
        let p = self.task.voice_platform.trim();
        let low = p.to_ascii_lowercase();
        if p.is_empty() || p.contains("微软") || low.contains("edge") {
            Some("edge")
        } else if p.contains("火山") || low.contains("volcano") {
            Some("volcano")
        } else if low.contains("cosy") || p.contains("克隆") {
            Some("cosyvoice")
        } else {
            None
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
    /// 本任务落盘的 `srt.json`（原版 PrepareSrtJsonAsync，批量页「另存 SRT JSON」查看）
    #[serde(default)]
    pub srt_json: String,
    /// 本任务落盘的 `gaixie_video.json`（原版 RunAnalysisAsync，批量页「另存改写 JSON」查看）
    #[serde(default)]
    pub gaixie_json: String,
}

/// 审核弹窗条目（原版 `BuildReviewList`：只列 `new_type == "narration"` 且文案非空的片段）
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ReviewItem {
    /// 在 clips 里的下标（按顺序回传编辑后的文案）
    pub idx: usize,
    /// 展示标签，如 `解说 [3.0-7.2s]`
    pub label: String,
    pub text: String,
}

/// 审核闸门返回的 future（原先内联写了一长串，抽别名消掉 complex-type 告警）
pub type AskFuture<'a> = std::pin::Pin<
    Box<dyn std::future::Future<Output = Result<Option<Vec<String>>>> + Send + 'a>,
>;

/// 手动审核闸门（原版 `ReviewCheck` → `BuildReviewList` / `ApplyReviewEdits`）：
/// task 在 P3 文案（含字数审核）之后暂停，把解说文案交给前端弹窗编辑；
/// `Ok(Some(texts))` = 用户确认（按顺序给出每段最终文案）；`Ok(None)` = 用户取消（任务终止）。
pub trait ReviewGate: Send + Sync {
    fn ask<'a>(&'a self, items: Vec<ReviewItem>) -> AskFuture<'a>;
}

pub struct Ctx2<'a> {
    pub cfg: &'a sj_core::Config,
    pub tools: &'a Tools,
    pub cancel: Arc<AtomicBool>,
    pub reporter: &'a dyn Reporter,
    pub job_id: &'a str,
    /// 审核闸门（仅 HTTP 服务端任务提供；CLI / 工具页为 None → 不做审核暂停）
    pub review: Option<&'a dyn ReviewGate>,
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

/// 原版配额：每秒 4 字（`DuanjuPrompts.cs`「按每秒约 4 字换算」）。
///
/// 这个数字是原版流畅度的算术根源，不是随手取的：配音语速快于 4 字/秒时，
/// 同样的画面时长里能塞进更多字，于是「配音时长」天然短于「画面时长」，
/// `rawSpeed = 画面 / (配音 + 0.5)` 落在 1.0~1.2 —— 画面基本按原速走，
/// 只在段首尾小幅居中裁切（原版 `CalculateSubSegments` 第二档），观感与原片一致。
/// 反过来按配音语速配额，配音会顶满画面，一动就必须慢放，才会一卡一卡。
pub const QUOTA_CPS: f64 = 4.0;

/// 每段目标字数：配额 × 段时长，保底 5 字，上限 90 字（片段时间异常时兜住）
pub fn quota_chars(dur: f64) -> usize {
    ((dur * QUOTA_CPS).round() as usize).clamp(5, 90)
}

/// 可读字数：排除空白与标点，和配音实际"念出来"的长度对齐
fn spoken_len(s: &str) -> usize {
    const PUNCT: &str = "、。，！？；：“”‘’（）《》…—·,.!?;:\"'()[]{}<>~～";
    s.chars().filter(|c| !c.is_whitespace() && !PUNCT.contains(*c)).count()
}

/// 从 LLM 输出里抠出 `[{id,text}]`，容忍前后的解释文字与代码块标记
fn parse_seg_json(txt: &str) -> Option<Vec<(usize, String)>> {
    let a = txt.find('[')?;
    let b = txt.rfind(']')?;
    if b <= a {
        return None;
    }
    let body = &txt[a..=b];
    if let Ok(v) = serde_json::from_str::<Vec<serde_json::Value>>(body) {
        let out: Vec<(usize, String)> = v
            .iter()
            .filter_map(|it| {
                let id = it.get("id")?.as_u64()? as usize;
                let t = it.get("text")?.as_str()?.trim().to_string();
                if t.is_empty() {
                    None
                } else {
                    Some((id, t))
                }
            })
            .collect();
        if !out.is_empty() {
            return Some(out);
        }
    }
    None
}

/// 段级文案改写：**一句对一段**，字数按原版配额给。
///
/// 这是原版流畅度的真正来源。返回长度与 `segs` 一致的句子列表，顺序一一对应，
/// 供 P4 逐句合成、P6 逐句映射画面。任何一段失败都退回该段原文，不静默丢句。
pub async fn rewrite_segmentwise(
    cfg: &sj_core::Config,
    model: &str,
    segs: &[Segment],
    mode: &str,
    style: &str,
    lang: &str,
) -> Result<Vec<String>> {
    let style_hint = match style {
        "短剧解说" => "本次是短剧解说：人物多、反转密，句子里要说清谁在做什么。",
        "影视解说" => "本次是影视解说：按镜头顺序讲清剧情与人物动机，允许适度情绪渲染。",
        _ => "本次是口播解说：口语化、有信息增量，别绕弯子。",
    };
    let lang_hint = match lang {
        "en" => "\nLanguage: English.",
        "ja" => "\nLanguage: 日本語。",
        _ => "",
    };
    let mode_hint = match mode {
        "no_change" => "只做断句与顺滑处理，不改变原意、不增删信息点；字数超标时优先精简修饰语。",
        "deep" => "允许重构表达、增强钩子与节奏，但人物、动作、因果不能错。",
        _ => "把原台词改写成通顺、口语化、有钩子的解说旁白，保留原有信息点与人物关系。",
    };

    let mut items = Vec::with_capacity(segs.len());
    for (i, s) in segs.iter().enumerate() {
        let dur = (s.end - s.start).max(0.1);
        items.push(serde_json::json!({
            "id": i + 1,
            "dur": (dur * 10.0).round() / 10.0,
            "need": quota_chars(dur),
            "text": s.text.trim(),
        }));
    }
    let list = serde_json::Value::Array(items).to_string();

    let system = format!(
        "你是短视频口播解说编剧。输入是待解说的子片段列表（JSON 数组），每项含：\
id（片段号）、dur（该片段画面时长，秒）、need（这句解说的目标字数）、text（原片台词，可能为空）。\n\
{mode_hint}\n\
硬性要求：\n\
1. 每句字数必须等于该项的 need（按汉字/字母/数字计，标点不计），允许 ±1；\n\
2. 每项只写一句话，不分句，不加引号、序号、注释；\n\
3. 顺序与输入一致，每项一条，不得遗漏、不得多出；\n\
4. 只输出 JSON 数组，元素形如 {{\"id\":3,\"text\":\"……\"}}，前后不要任何其他文字。"
    );
    let user = format!("{style_hint}{lang_hint}\n子片段列表：\n{list}");

    let opts = sj_ai::ChatOpts {
        base: cfg.llm_base.clone(),
        key: cfg.llm_key.clone(),
        model: if model.trim().is_empty() { cfg.llm_model.clone() } else { model.to_string() },
        system,
        user,
        temperature: 0.6,
    };
    let raw = sj_ai::chat(&opts).await?;
    let got = parse_seg_json(&raw).ok_or_else(|| anyhow::anyhow!("段级文案不是合法 JSON 数组：{}", raw.chars().take(200).collect::<String>()))?;

    let mut out: Vec<Option<String>> = vec![None; segs.len()];
    for (id, text) in got {
        if id >= 1 && id <= segs.len() {
            out[id - 1] = Some(text);
        }
    }

    // 二审：字数偏离配额的段，按原版「文案审核」再压一次。原版这一步是独立提示词
    // （DuanjuShenheWenan），专门把字数拉回区间，否则配音时长与画面时长对不上。
    let bad: Vec<usize> = (0..segs.len())
        .filter(|&i| match &out[i] {
            None => true,
            Some(t) => {
                let need = quota_chars((segs[i].end - segs[i].start).max(0.1));
                let n = spoken_len(t);
                n + 2 < need || n > need + 2
            }
        })
        .collect();
    if !bad.is_empty() {
        let mut fix_items = Vec::with_capacity(bad.len());
        for &i in &bad {
            let dur = (segs[i].end - segs[i].start).max(0.1);
            fix_items.push(serde_json::json!({
                "id": i + 1,
                "dur": (dur * 10.0).round() / 10.0,
                "need": quota_chars(dur),
                "text": segs[i].text.trim(),
                "current": out[i].clone().unwrap_or_default(),
            }));
        }
        let fix_list = serde_json::Value::Array(fix_items).to_string();
        let system2 = "你是短视频解说文案审核员。输入是字数不达标的片段（JSON 数组），每项含 \
id、dur（画面时长，秒）、need（目标字数）、text（原片台词）、current（当前文案）。\n\
对每项重写一句解说旁白，要求：\n\
1. 字数严格等于 need（按汉字/字母/数字计，标点不计），必须数清楚；\n\
2. 只写一句话，保留原片该段的核心信息，不编造画面里没有的内容；\n\
3. 顺序与输入一致，不得遗漏、不得多出；\n\
4. 只输出 JSON 数组，元素形如 {\"id\":3,\"text\":\"……\"}。";
        let opts2 = sj_ai::ChatOpts {
            base: cfg.llm_base.clone(),
            key: cfg.llm_key.clone(),
            model: if model.trim().is_empty() { cfg.llm_model.clone() } else { model.to_string() },
            system: system2.to_string(),
            user: format!("{style_hint}{lang_hint}\n待修片段：\n{fix_list}"),
            temperature: 0.35,
        };
        if let Ok(raw2) = sj_ai::chat(&opts2).await {
            if let Some(got2) = parse_seg_json(&raw2) {
                for (id, text) in got2 {
                    if id >= 1 && id <= segs.len() {
                        // 只接受更接近配额的版本，别把合格的改坏
                        let need = quota_chars((segs[id - 1].end - segs[id - 1].start).max(0.1));
                        let new_d = (spoken_len(&text) as i64 - need as i64).abs();
                        let old_d = out[id - 1]
                            .as_ref()
                            .map(|t| (spoken_len(t) as i64 - need as i64).abs())
                            .unwrap_or(i64::MAX);
                        if new_d <= old_d {
                            out[id - 1] = Some(text);
                        }
                    }
                }
            }
        }
    }

    // 兜底：仍缺失的段用原文，绝不丢句（丢句会让逐句映射整段错位）
    let mut lines = Vec::with_capacity(segs.len());
    for (i, o) in out.into_iter().enumerate() {
        lines.push(o.unwrap_or_else(|| segs[i].text.trim().to_string()));
    }
    Ok(lines)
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
    format!("&H00{}{}{}", b, g, r).to_uppercase()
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
    /// 原版剪映版字幕：直接给定像素字号（剪映字号换算结果）；`Some` 时按原版剪映草稿样式烧制
    /// （微软雅黑常规、白字黑边 0.06×字号、无阴影）。`None` 走直出版的 4.2× 换算 + 加粗。
    pub px_size: Option<u32>,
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
    let jy = st.px_size.is_some();
    let bold = if jy { 0 } else { -1 };
    // 字号按 1080 宽基准换算到实际画布（原版剪映版直接给像素字号）
    let scale = st.play_h as f32 / 1920.0;
    let size = match st.px_size {
        Some(px) => px.max(18) as f32,
        None => ((st.size as f32) * 4.2 * scale.max(0.4)).round().max(18.0),
    };
    let kw_size = if st.px_size.is_some() {
        size
    } else if st.kw_size > 0 {
        ((st.kw_size as f32) * 4.2 * scale.max(0.4)).round().max(18.0)
    } else {
        size * 1.06
    };
    // 原版剪映草稿文本样式：border_width 0.06（描边约为字号的 6%），无阴影
    let (outline_w, shadow_w) = if jy { ((size * 0.06).round().max(2.0), 0) } else { (3.0, 1) };
    let margin_v = if jy {
        (st.play_h as f32 * 0.105).round() as u32
    } else {
        (st.play_h as f32 * 0.10) as u32
    };
    let kw_font = if st.kw_font.trim().is_empty() { st.font.clone() } else { st.kw_font.clone() };
    let hz_size = size * 1.5;
    let mut s = String::new();
    s.push_str("[Script Info]\nScriptType: v4.00+\nWrapStyle: 2\nScaledBorderAndShadow: yes\n");
    s.push_str(&format!("PlayResX: {}\nPlayResY: {}\n\n", st.play_w, st.play_h));
    s.push_str("[V4+ Styles]\n");
    s.push_str("Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n");
    s.push_str(&format!(
        "Style: Default,{},{},{},&H000000FF,{},{},{},0,0,0,100,100,0,0,1,{},{},2,60,60,{},1\n",
        st.font, size as u32, hex_to_ass(&st.text_color), hex_to_ass(&st.border_color),
        hex_to_ass(&st.text_color), bold,
        outline_w, shadow_w, margin_v
    ));
    s.push_str(&format!(
        "Style: Kw,{},{},{},&H000000FF,{},{},{},0,0,0,100,100,0,0,1,4,1,2,60,60,{},1\n",
        kw_font, kw_size as u32, hex_to_ass(&st.kw_color), hex_to_ass(&st.kw_border),
        hex_to_ass(&st.kw_color), bold,
        margin_v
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
    // 两套独立管线（对齐原版）：
    //   * 剪映版（quchong_jianying / batch_jianying）：原片 + 三档变速合成一镜到底 + 字幕样式取剪映草稿；
    //     P8 导出真实剪映草稿。
    //   * 直出版（quchong_zhichu / batch_zhichu / batch_duanju / duanju / yingshi）：走原版 QuChongZhiChu
    //     RenderVideoAsync 独立管线（direct.rs）：遮挡原字幕 → 逐段渲染（setpts/居中裁/loudnorm）→ 连续原声段合并 →
    //     concat → 扫光/画中画 → 成片音轨再 ASR 出字幕 → BuildSegAss → 烧录混音。直出版不导出剪映草稿（原版同）。
    let jy_like = matches!(job.profile.as_str(), "quchong_jianying" | "batch_jianying");
    // 批量直出（原版 PiliangZhiChu）：解说段配音 trim_center=true → 段时长取 min(配音, 原段)，居中裁不变速
    let mut direct_task = job.task.clone();
    if matches!(job.profile.as_str(), "batch_zhichu" | "batch_duanju") {
        direct_task.trim_center = true;
    }
    let direct_no_rewrite = !jy_like && job.dedup_only;
    let out_dir = if task.output_path.trim().is_empty() {
        PathBuf::from(&ctx.cfg.out_dir)
    } else {
        PathBuf::from(&task.output_path)
    };
    // 直出版（单页 QuChongZhiChu L1897 / 批量 PiliangZhiChu）：成片写进 `<输出目录>\处理成功\<成片名>.mp4`
    let out_dir = if jy_like { out_dir } else { out_dir.join("处理成功") };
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
    let work = sj_core::work_dir().join(format!("{}-{}{}", sj_core::timestamp(), stem, tag));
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
    // 原版二创片段表（P2.5 归类 → P3 文案 → P4 配音后每段都有目标时长），P6 逐段映射用
    let mut pieces: Vec<crate::timeline::Piece> = Vec::new();
    // 配音轨总长（= Σ 各段目标时长，与成片时间轴总长一致）
    let mut voice_total: f64 = 0.0;
    let mut bgm_path: Option<PathBuf> = None;
    // 剪映草稿条目（原版 ConvertToPipeiJson 的 Config.PipeiListModel）：P4 装配时逐段收集，P8 写真实草稿
    let mut draft_items: Vec<crate::jianying_draft::DraftItem> = Vec::new();
    // 直出版条目（原版 ConvertToPipeiJson 的 PipeiListModel，P6 交给 direct.rs 逐段渲染）
    let mut direct_items: Vec<crate::direct::DirectItem> = Vec::new();
    let mut title = String::new();
    let mut srt_json_out = String::new();
    let mut gaixie_json_out = String::new();

    if !job.dedup_only {
        // 字幕来源优先级（原版）：批量页逐任务预识别的 SRT JSON → 视频字幕缓存（原版 VideoDatabase）→ 现场识别
        let mut pre_segs: Option<Vec<Segment>> = None;
        let mut pre_src = "";
        if !job.srt_json.trim().is_empty() {
            match crate::asr_rec::read_srt_json(Path::new(job.srt_json.trim())) {
                Some(s) if !s.is_empty() => {
                    pre_segs = Some(s);
                    pre_src = "指定 SRT JSON";
                }
                _ => ctx.log("WARN", &format!("指定字幕 JSON 无效或为空：{}，改走自动识别", job.srt_json)),
            }
        }
        if pre_segs.is_none() {
            if let Some(s) = crate::asr_rec::read_cache(input) {
                if !s.is_empty() {
                    pre_segs = Some(s);
                    pre_src = "字幕缓存（同原版 VideoDatabase）";
                }
            }
        }
        if let Some(segs) = pre_segs {
            ctx.stage("P1/P2 字幕", 0.0);
            ctx.check()?;
            segments = segs;
            asr_segs = segments.clone();
            script = asr_segs.iter().map(|s| s.text.trim()).collect::<Vec<_>>().join("");
            ctx.log("INFO", &format!("使用{pre_src}：{} 段 / {} 字", asr_segs.len(), script.chars().count()));
            timed("P1/P2 字幕", Instant::now(), pre_src);
        } else {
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

            // ---- P2 识别（火山 ASR / 本机 Whisper·SenseVoice，对齐原版 SubtitleService）
            if has_audio {
                ctx.stage("P2 字幕识别", 0.0);
                ctx.check()?;
                let t = Instant::now();
                let acfg = crate::asr_rec::AsrCfg {
                    subtitle_source: &job.subtitle_source,
                    zimu_api_key: &job.zimu_api_key,
                    zimu_resource_id: &job.zimu_resource_id,
                    upload_key: &job.upload_key,
                    local_url: ctx.cfg.asr_url(),
                    engine: &ctx.cfg.asr_engine,
                };
                ctx.log(
                    "INFO",
                    &format!("字幕识别：{}", crate::asr_rec::describe(&job.subtitle_source, &job.zimu_api_key, &ctx.cfg.asr_engine)),
                );
                match crate::asr_rec::recognize_file(&ctx.tools.ffmpeg, input, &acfg, &work).await {
                    Ok((segs, engine)) => {
                        script = segs.iter().map(|s| s.text.trim()).collect::<Vec<_>>().join("");
                        segments = segs;
                        asr_segs = segments.clone();
                        ctx.log("INFO", &format!("识别 {} 段 / {} 字（{engine}）", segments.len(), script.chars().count()));
                        if let Some(cp) = crate::asr_rec::write_cache(input, &asr_segs) {
                            ctx.log("INFO", &format!("字幕已写入缓存：{}", cp.display()));
                        }
                        timed("P2 字幕识别", t, &format!("{} 段 · {engine}", segments.len()));
                    }
                    Err(e) => {
                        ctx.log("WARN", &format!("字幕识别不可用：{e:#}"));
                        timed("P2 字幕识别", t, "失败");
                    }
                }
            }
        }
        // 原版 PrepareSrtJsonAsync / RunAnalysisAsync 落盘：工作目录 srt.json（供「另存 SRT JSON」查看）
        if !asr_segs.is_empty() {
            let sjp = work.join("srt.json");
            match crate::asr_rec::write_srt_json(&sjp, &asr_segs) {
                Ok(()) => {
                    srt_json_out = sjp.to_string_lossy().to_string();
                    ctx.log("INFO", &format!("字幕 JSON 已保存：{}", sjp.display()));
                }
                Err(e) => ctx.log("WARN", &format!("字幕 JSON 保存失败：{e:#}")),
            }
        }

// ---- P2.5 片段归类（原版 QuChongJianYing.RunAnalysisAsync）
        // 把逐条字幕按语义合并成「片段」并标类型；片段间隔 >1.5s 补 hua 画面段 →
        // 片段表连续覆盖整条视频，每段画面 ↔ 每段文案 ↔ 每段配音 一一对应（原版的数据模型）。
        // 原版开头先查 VideoDatabase.GetGaixieAnalysis(videoPath) 缓存，命中就直接复用归类结果。
        let mut clips: Vec<crate::clips::Clip> = Vec::new();
        if !asr_segs.is_empty() {
            ctx.stage("P2.5 片段归类", 0.0);
            ctx.check()?;
            let t = Instant::now();
            let cached = crate::asr_rec::read_gaixie_cache(input);
            let (cs, cnote, ai_ok, fresh) = if let Some(segs) = cached {
                use crate::clips::ClipKind;
                let cs: Vec<crate::clips::Clip> = segs
                    .into_iter()
                    .map(|(sta, end, kind, orig)| crate::clips::Clip {
                        sta,
                        end,
                        kind: match kind.as_str() {
                            "srt" => ClipKind::Dialogue,
                            "hua" => ClipKind::Picture,
                            _ => ClipKind::Narration,
                        },
                        orig,
                        text: String::new(),
                        audio: None,
                        audio_dur: 0.0,
                    })
                    .collect();
                let n = cs.len();
                (cs, format!("缓存命中（原版 VideoDatabase.GetGaixieAnalysis）：{n} 段，跳过归类模型"), true, false)
            } else {
                let model = job.model_for("rewrite_analysis").unwrap_or_else(|| ctx.cfg.llm_model.clone());
                let (cs, cn, ok) = crate::clips::classify_clips(ctx.cfg, &model, &asr_segs).await;
                (cs, cn, ok, true)
            };
            if ai_ok {
                ctx.log("INFO", &format!("片段归类：{cnote}"));
            } else {
                ctx.log("WARN", &format!("片段归类：{cnote}"));
            }
            clips = cs;
            timed("P2.5 片段归类", t, &cnote);
            // 原版 RunAnalysisAsync 落盘 gaixie_video.json（批量页「另存改写 JSON」查看）+ 写归类缓存
            if !clips.is_empty() {
                let segs: Vec<(f64, f64, String, String)> = clips
                    .iter()
                    .map(|c| (c.sta, c.end, c.kind.as_str().to_string(), c.orig.clone()))
                    .collect();
                let gj = work.join("gaixie_video.json");
                match crate::asr_rec::write_gaixie_json(&gj, &segs) {
                    Ok(()) => {
                        gaixie_json_out = gj.to_string_lossy().to_string();
                        ctx.log("INFO", &format!("改写分析 JSON 已保存：{}", gj.display()));
                    }
                    Err(e) => ctx.log("WARN", &format!("改写分析 JSON 保存失败：{e:#}")),
                }
                if fresh && ai_ok {
                    if let Some(cp) = crate::asr_rec::write_gaixie_cache(input, &segs) {
                        ctx.log("INFO", &format!("归类缓存已保存（原版 VideoDatabase.SaveGaixieAnalysis）：{}", cp.display()));
                    }
                }
                // 归类 AI 失败走贪心兜底时不写缓存（原版失败会抛异常不落盘，避免把兜底结果永久缓存）
                if fresh && !ai_ok {
                    ctx.log("WARN", "片段归类为兜底结果（AI 失败），本次不写归类缓存");
                }
            }
        }

        // ---- P3 文案（原版 GenerateRewriteAsync：整篇一次批量改写 + 区间字数，随后审核）
        let t = Instant::now();
        let mode = task.rewrite_mode();
        let mut note3 = "沿用原文本".to_string();
        let cps = crate::clips::clip_cps(task.speed);
        // 批量直出（batch_zhichu / batch_duanju）走原版 PiliangZhiChu 的 ZhiChuGaiXieWenAn + 简单/深度修改；
        // 直出单页（quchong_zhichu）在「改写模式=扰动改写」时走原版 QuChongZhiChu 的 disrupt 分支
        let is_batch_direct = matches!(job.profile.as_str(), "batch_zhichu" | "batch_duanju");
        let use_disrupt = job.profile == "quchong_zhichu" && task.rewrite_disrupt && mode != "no_change";
        if !clips.is_empty() {
            ctx.stage("P3 文案", 0.0);
            ctx.check()?;
            ctx.log(
                "INFO",
                &format!(
                    "文案口径：配音语速标定 {:.2} 字/秒（{:.2} × 界面语速 {:.2}）；解说段字数区间 = 原文长度 ×0.8~1.2，其余段 = 段时长 × 语速 ×0.8~1.2（下限 10 字）",
                    cps,
                    crate::clips::TTS_CPS_1X,
                    task.speed
                ),
            );
            if mode == "off" || mode == "no_change" {
                for c in clips.iter_mut() {
                    if crate::clips::need_narration(c, task.keep_original) {
                        c.kind = crate::clips::ClipKind::Narration;
                        c.text = c.orig.trim().to_string();
                    }
                }
                script = clips.iter().filter(|c| c.dubbed()).map(|c| c.text.clone()).collect::<Vec<_>>().join("");
                note3 = format!("不改写文案 · {} 段（需配音 {} 段）", clips.len(), clips.iter().filter(|c| c.dubbed()).count());
            } else if use_disrupt {
                // 原版 QuChongZhiChu.GenerateRewriteAsync 的 disrupt 分支（改写模式=扰动改写）
                let model = job.model_for("script").unwrap_or_else(|| ctx.cfg.llm_model.clone());
                ctx.log(
                    "INFO",
                    &format!(
                        "改写模式：扰动改写（改写方式 {} · 保留原片比例 {}% · 目标时长 {}%{} · 保留开头 {}）",
                        if !task.rewrite_prompt.trim().is_empty() {
                            "自定义提示词".to_string()
                        } else if task.disrupt_main_line {
                            "主线剧情".to_string()
                        } else {
                            "深度改写".to_string()
                        },
                        task.original_ratio_index.clamp(0, 10) * 10,
                        task.duration_percent,
                        if task.rewrite_prompt.trim().is_empty() { String::new() } else { format!(" · 自定义提示词 {} 字", task.rewrite_prompt.trim().chars().count()) },
                        if task.keep_opening { "是" } else { "否" }
                    ),
                );
                let dopts = crate::clips::DisruptOpts {
                    main_line: task.disrupt_main_line,
                    ratio_index: task.original_ratio_index,
                    duration_percent: task.duration_percent,
                    custom_prompt: &task.rewrite_prompt,
                    keep_opening: task.keep_opening,
                    lang: &task.language_code,
                };
                match crate::clips::rewrite_disrupt(ctx.cfg, &model, &clips, &dopts).await {
                    Ok(new_clips) => {
                        clips = new_clips;
                        for (i, c) in clips.iter().enumerate() {
                            match c.kind {
                                crate::clips::ClipKind::Narration => ctx.log(
                                    "INFO",
                                    &format!(
                                        "  文案 #{} [{:.2}-{:.2}s {:.2}s] 解说 {} 字（原片段：{}） {}",
                                        i + 1, c.sta, c.end, c.dur(), crate::clips::spoken_len(&c.text), if c.orig.trim().is_empty() { "无对应原片段" } else { c.orig.trim() }, c.text
                                    ),
                                ),
                                crate::clips::ClipKind::Dialogue => ctx.log("INFO", &format!("  对白 #{} [{:.2}-{:.2}s {:.2}s] 保留原声", i + 1, c.sta, c.end, c.dur())),
                                crate::clips::ClipKind::Picture => ctx.log("INFO", &format!("  画面 #{} [{:.2}-{:.2}s {:.2}s] 原片画面留白", i + 1, c.sta, c.end, c.dur())),
                            }
                        }
                        // 字数审核（原版 disrupt 分支同样调用 AuditGaixieNarrationAsync）
                        let na = crate::clips::audit_clips(ctx.cfg, &model, &mut clips, cps, &task.language_code).await;
                        ctx.log("INFO", &na.to_string());
                        script = clips.iter().filter(|c| c.dubbed()).map(|c| c.text.trim().to_string()).collect::<Vec<_>>().join("");
                        note3 = format!("扰动改写 · {} 段（需配音 {} 段）", clips.len(), clips.iter().filter(|c| c.dubbed()).count());
                    }
                    Err(e) => return Err(e.context("扰动改写失败")),
                }
            } else {
                let model = job.model_for("script").unwrap_or_else(|| ctx.cfg.llm_model.clone());
                // 批量直出 → ZhiChuGaiXieWenAn（简单/深度修改）；其余（剪映版 / 直出单页普通改写 / 短剧 / 影视）→ GaixieBatchWenAn2
                let rw = if is_batch_direct {
                    crate::clips::rewrite_clips_zhichu(ctx.cfg, &model, &mut clips, &task.language_code, task.keep_original, cps, mode == "deep").await
                } else {
                    crate::clips::rewrite_clips(ctx.cfg, &model, &mut clips, &task.language_code, task.keep_original, cps, task.keep_opening).await
                };
                match rw {
                    Ok(r) => {
                        ctx.log("INFO", &format!("批量文案：{}", r.note));
                        if !r.script.is_empty() {
                            script = r.script.clone();
                        }
                        // 逐段明细：核验每段写了什么、字数落没落在区间里
                        for (i, c) in clips.iter().enumerate() {
                            if c.dubbed() {
                                let (mn, mx) = if is_batch_direct { crate::clips::quota_range_zhichu(c, cps) } else { crate::clips::quota_range(c, task.keep_original, cps) };
                                ctx.log(
                                    "INFO",
                                    &format!(
                                        "  文案 #{} [{:.2}-{:.2}s {:.2}s] 原 {} 字 → 新 {} 字（区间 {}~{}） {}",
                                        i + 1,
                                        c.sta,
                                        c.end,
                                        c.dur(),
                                        crate::clips::full_len(c.orig.trim()),
                                        crate::clips::spoken_len(&c.text),
                                        mn,
                                        mx,
                                        c.text
                                    ),
                                );
                            } else if c.kind == crate::clips::ClipKind::Picture {
                                ctx.log("INFO", &format!("  画面 #{} [{:.2}-{:.2}s {:.2}s] 纯画面留白（不配音）", i + 1, c.sta, c.end, c.dur()));
                            } else {
                                ctx.log("INFO", &format!("  对白 #{} [{:.2}-{:.2}s {:.2}s] 保留原声：{}", i + 1, c.sta, c.end, c.dur(), c.orig));
                            }
                        }
                        // 字数审核（原版 AuditGaixieNarrationAsync）
                        let na = crate::clips::audit_clips(ctx.cfg, &model, &mut clips, cps, &task.language_code).await;
                        ctx.log("INFO", &na.to_string());
                        if na.contains("送重写") {
                            script = clips.iter().filter(|c| c.dubbed()).map(|c| c.text.clone()).collect::<Vec<_>>().join("");
                            for (i, c) in clips.iter().enumerate() {
                                if !c.dubbed() {
                                    continue;
                                }
                                let (mn, mx) = if is_batch_direct { crate::clips::quota_range_zhichu(c, cps) } else { crate::clips::quota_range(c, task.keep_original, cps) };
                                ctx.log(
                                    "INFO",
                                    &format!("  文案 #{} [审核后] {} 字（区间 {}~{}） {}", i + 1, crate::clips::spoken_len(&c.text), mn, mx, c.text),
                                );
                            }
                        }
                        note3 = format!("{} · {} 段（需配音 {} 段）", r.note, clips.len(), clips.iter().filter(|c| c.dubbed()).count());
                    }
                    Err(e) => {
                        if mode == "deep" {
                            return Err(e.context("深度改写失败（该模式要求文案必须生成成功）"));
                        }
                        // 批量文案失败：退回原文照配，并在日志与阶段备注里写明（不静默）
                        ctx.log("WARN", &format!("批量文案失败，退回原文照读：{e:#}"));
                        for c in clips.iter_mut() {
                            if crate::clips::need_narration(c, task.keep_original) {
                                c.kind = crate::clips::ClipKind::Narration;
                                c.text = c.orig.trim().to_string();
                            }
                        }
                        script = clips.iter().filter(|c| c.dubbed()).map(|c| c.text.clone()).collect::<Vec<_>>().join("");
                        note3 = format!("批量文案失败·退回原文({} 段)", clips.len());
                    }
                }
            }
        }
        timed("P3 文案", t, &note3);

        // ---- P3.5 手动审核（原版 QuChongZhiChu / QuChongJianYing 的 ReviewCheck：
        //      改写 + 字数审核之后弹窗逐段编辑解说文案，用户确认后再进入配音）
        if let Some(gate) = ctx.review {
            if task.review && matches!(job.profile.as_str(), "quchong_zhichu" | "quchong_jianying") && !clips.is_empty() {
                let items: Vec<ReviewItem> = clips
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| c.dubbed())
                    .map(|(i, c)| ReviewItem {
                        idx: i,
                        label: format!("解说 {} [{:.1}-{:.1}s]", i + 1, c.sta, c.end),
                        text: c.text.clone(),
                    })
                    .collect();
                if !items.is_empty() {
                    ctx.stage("P3.5 审核文案", 0.5);
                    ctx.log("INFO", &format!("等待人工审核：{} 段解说文案（确认或修改后继续配音）", items.len()));
                    match gate.ask(items).await {
                        Ok(Some(texts)) => {
                            let mut changed = 0usize;
                            let mut k = 0usize;
                            for c in clips.iter_mut() {
                                if c.dubbed() {
                                    if let Some(t) = texts.get(k) {
                                        let t = t.trim();
                                        if !t.is_empty() && t != c.text.trim() {
                                            c.text = t.to_string();
                                            changed += 1;
                                        }
                                    }
                                    k += 1;
                                }
                            }
                            script = clips.iter().filter(|c| c.dubbed()).map(|c| c.text.trim().to_string()).collect::<Vec<_>>().join("");
                            ctx.log("INFO", &format!("人工审核完成：{} 段解说，修改 {} 段，继续配音", k, changed));
                        }
                        Ok(None) => {
                            ctx.log("WARN", "人工审核被取消，终止本次任务");
                            ctx.cancel.store(true, Ordering::SeqCst);
                            ctx.check()?;
                        }
                        Err(e) => ctx.log("WARN", &format!("审核等待异常（按原样继续）：{e:#}")),
                    }
                }
            }
        }

        // ---- P4 逐段配音（原版 DubAllAsync / DubOneItemAsync / TrimAudioSilenceAsync）
        ctx.stage("P4 配音", 0.0);
        ctx.check()?;
        let t = Instant::now();
        let max_chars = job.jianying.max_chars();
        let mut note4 = "跳过（无文案或未配置配音）".to_string();
        let kind_opt = job.voice_kind();
        let dub_ids: Vec<usize> = clips.iter().enumerate().filter(|(_, c)| c.dubbed()).map(|(i, _)| i).collect();
        if !dub_ids.is_empty() && kind_opt.is_none() {
            bail!(
                "配音平台「{}」尚未接入（当前支持：微软 EdgeTTS、火山 TTS、CosyVoice），请改选已支持的配音平台",
                task.voice_platform
            );
        }
        let kind = kind_opt.unwrap_or("edge");
        let tts_ready = if dub_ids.is_empty() {
            true
        } else {
            match kind {
                "edge" => true,
                "volcano" => {
                    !job.volcano_tts_api_key.trim().is_empty()
                        || (!job.volcano_tts_app_id.trim().is_empty() && !job.volcano_tts_token.trim().is_empty())
                }
                _ => !ctx.cfg.voice_ref_wav.trim().is_empty() && Path::new(&ctx.cfg.voice_ref_wav).is_file(),
            }
        };
        if !dub_ids.is_empty() && !tts_ready {
            bail!(
                "{} 配音未就绪：{}，无法跳过配音直接出片",
                kind,
                match kind {
                    "volcano" => "未配置火山 AppID / Token",
                    _ => "未配置 CosyVoice 参考音（voice_ref_wav 为空或文件不存在）",
                }
            );
        }
        if tts_ready {
            ctx.log(
                "INFO",
                &format!("配音方式：{}（{}）· 语速 {} · 逐段独立合成 + 裁首尾静音", task.voice_platform, task.voice_name, task.speed),
            );
            let edge = sj_ai::EdgeTts {
                voice: task.voice_code.clone(),
                rate: task.speed.max(0.1),
                pitch: task.pitch,
                volume: task.volume,
            };
            let v_app = job.volcano_tts_app_id.clone();
            let v_tok = job.volcano_tts_token.clone();
            let v_key = job.volcano_tts_api_key.clone();
            let v_uid = if job.volcano_tts_uid.trim().is_empty() {
                job.volcano_tts_app_id.clone()
            } else {
                job.volcano_tts_uid.clone()
            };
            let v_clu = if job.volcano_cluster.trim().is_empty() {
                "volcano_tts".to_string()
            } else {
                job.volcano_cluster.clone()
            };
            let v_code = task.voice_code.clone();
            let cosy_url = ctx.cfg.cosyvoice_url.clone();
            let cosy_ref = ctx.cfg.voice_ref_wav.clone();
            let cosy_pt = ctx.cfg.voice_prompt_text.clone();
            let speed = task.speed;
            let pitch = task.pitch;
            let volume = task.volume;
            // 并发合成：原版是 2 路 SemaphoreSlim；在线合成每段一次 TLS 握手，6 路足够稳又快一倍
            const DUB_CONC: usize = 6;
            let mut done = 0usize;
            for round in 0..2 {
                let todo: Vec<usize> = dub_ids.iter().copied().filter(|&i| clips[i].audio.is_none()).collect();
                if todo.is_empty() {
                    break;
                }
                if round > 0 {
                    ctx.log("WARN", &format!("配音补跑 {} 段（上一轮失败）", todo.len()));
                }
                for chunk in todo.chunks(DUB_CONC) {
                    ctx.check()?;
                    let mut handles = Vec::with_capacity(chunk.len());
                    for &i in chunk {
                        let text = clips[i].text.clone();
                        let wav = work.join(format!("v{:04}.wav", i));
                        let src = work.join(format!("v{:04}.src", i));
                        let ff = ctx.tools.ffmpeg.clone();
                        let edge2 = edge.clone();
                        let kind_s = kind.to_string();
                        let (a_app, a_tok, a_clu, a_code) = (v_app.clone(), v_tok.clone(), v_clu.clone(), v_code.clone());
                        let (a_key, a_uid) = (v_key.clone(), v_uid.clone());
                        let (c_url, c_ref, c_pt) = (cosy_url.clone(), cosy_ref.clone(), cosy_pt.clone());
                        handles.push(tokio::spawn(async move {
                            let t0 = Instant::now();
                            let r: Result<f64> = async {
                                let bytes = match kind_s.as_str() {
                                    "edge" => sj_ai::edge_tts(&edge2, &text).await?,
                                    "volcano" => {
                                        let vt = sj_ai::VolcanoTts {
                                            app_id: a_app,
                                            token: a_tok,
                                            cluster: a_clu,
                                            api_key: a_key,
                                            uid: a_uid,
                                            voice_type: a_code,
                                            speed,
                                            pitch,
                                            volume,
                                            encoding: "mp3".into(),
                                        };
                                        sj_ai::volcano_tts(&vt, &text).await?
                                    }
                                    _ => sj_ai::tts(&c_url, &text, &c_ref, &c_pt, speed).await?,
                                };
                                tokio::fs::write(&src, &bytes).await.with_context(|| format!("写 {}", src.display()))?;
                                let d = crate::tts_block::finalize_clip_wav(&ff, &src, &wav).await;
                                let _ = tokio::fs::remove_file(&src).await;
                                d
                            }
                            .await;
                            (i, r, t0.elapsed().as_secs_f64())
                        }));
                    }
                    for h in handles {
                        let (i, r, cost) = h.await.context("配音任务异常退出")?;
                        done += 1;
                        match r {
                            Ok(d) => {
                                clips[i].audio = Some(work.join(format!("v{:04}.wav", i)));
                                clips[i].audio_dur = d;
                                let c = &clips[i];
                                ctx.log(
                                    "INFO",
                                    &format!(
                                        "  配音 #{} [{:.2}-{:.2}s {:.2}s] {} 字 → {:.2}s（合成 {:.1}s，源/配 倍速 {:.3}）",
                                        i + 1,
                                        c.sta,
                                        c.end,
                                        c.dur(),
                                        crate::clips::spoken_len(&c.text),
                                        d,
                                        cost,
                                        c.dur() / d.max(0.05)
                                    ),
                                );
                            }
                            Err(e) => {
                                ctx.log("WARN", &format!("  配音 #{} 失败：{e:#}", i + 1));
                            }
                        }
                        ctx.stage("P4 配音", (done as f32 / dub_ids.len().max(1) as f32).min(0.99));
                    }
                }
            }
            let failed: Vec<usize> = dub_ids.iter().copied().filter(|&i| clips[i].audio.is_none()).collect();
            if !failed.is_empty() {
                // 原版 DubVerifyHelper 重试后仍失败会终止本次创作；这里同样不静默放行（缺段会让时间轴错位）
                let ids: Vec<String> = failed.iter().map(|i| format!("#{}", i + 1)).collect();
                bail!("配音失败：{} 段（{}）重试后仍未成功，终止本次创作", failed.len(), ids.join("、"));
            }
            ctx.log("INFO", &format!("逐段配音完成：{} 段，耗时 {:.1}s", dub_ids.len(), t.elapsed().as_secs_f64()));

            // 组装配音轨 + 字幕段 + 时间轴片段表（原版 ConvertToPipeiJson → BuildDraftContent）
            //   解说段 → 配音真实时长；对白段（保留原片）→ 原声切片；画面段 → 静音；
            //   每段「目标时长」随后交给 timeline::build_pieces 做原版三档变速。
            //   原版 JianyingCfg.EndPaddingMs：解说段说完后再留 pad 秒空白，目标时长 = 配音时长 + pad
            //   （对白/画面段不补）。剪映版按配置生效；是否走剪映版由 jy_like 决定。
            let pad_sec = if jy_like { job.jianying.end_padding_ms as f64 / 1000.0 } else { 0.0 };
            let mut out_segments: Vec<Segment> = Vec::new();
            let mut files: Vec<PathBuf> = Vec::new();
            let mut cursor = 0.0f64;
            for (i, c) in clips.iter().enumerate() {
                let dubbed = c.dubbed() && c.audio.is_some();
                let raw_target = if dubbed { c.audio_dur.max(0.2) } else { c.dur() };
                if !jy_like {
                    // 直出版：不做整轨拼接/时间轴映射，逐段交给 direct.rs（原版 PipeiListModel 的 narration/srt/hua）
                    let dk = match c.kind {
                        crate::clips::ClipKind::Narration => "narration",
                        crate::clips::ClipKind::Dialogue => "srt",
                        _ => "hua",
                    };
                    direct_items.push(crate::direct::DirectItem {
                        kind: dk.into(),
                        sta: c.sta,
                        end: c.end,
                        text: if dubbed { c.text.clone() } else { String::new() },
                        audio: if dubbed { c.audio.clone() } else { None },
                        audio_dur: if dubbed { raw_target } else { 0.0 },
                    });
                    cursor += raw_target;
                    continue;
                }
                let target = if dubbed { raw_target + pad_sec } else { raw_target };
                // 原版只为 narration（已改写文案）生成字幕；对白段没有字幕轨（draft text 轨只来自 narration）
                if dubbed {
                    out_segments.extend(crate::clips::subtitle_segments(&c.text, cursor, target, max_chars));
                }
                let item_wav = work.join(format!("clip_{:04}.wav", i));
                if dubbed {
                    if pad_sec > 0.001 {
                        let src = c.audio.clone().unwrap();
                        match crate::tts_block::pad_tail_24k(&src, &item_wav, pad_sec) {
                            Ok(_) => files.push(item_wav.clone()),
                            Err(e) => {
                                ctx.log("WARN", &format!("配音补留白失败（#{}），改用未补留白版本：{e:#}", i + 1));
                                files.push(src);
                            }
                        }
                    } else {
                        files.push(c.audio.clone().unwrap());
                    }
                } else if c.kind == crate::clips::ClipKind::Dialogue {
                    match crate::tts_block::slice_original_audio(&ctx.tools.ffmpeg, input, c.sta, target, &item_wav).await {
                        Ok(()) => files.push(item_wav.clone()),
                        Err(e) => {
                            ctx.log("WARN", &format!("原声切片失败（#{}），该段改静音：{e:#}", i + 1));
                            crate::tts_block::write_silence_24k(&item_wav, target)?;
                            files.push(item_wav.clone());
                        }
                    }
                } else {
                    crate::tts_block::write_silence_24k(&item_wav, target)?;
                    files.push(item_wav.clone());
                }
                pieces.push(crate::timeline::Piece { sta: c.sta, end: c.end, target: Some(target) });
                {
                    let (dk, dtext, daudio, adur) = if dubbed {
                        ("narration", c.text.clone(), c.audio.clone(), raw_target)
                    } else {
                        let k = match c.kind {
                            crate::clips::ClipKind::Narration => "narration",
                            crate::clips::ClipKind::Dialogue => "srt",
                            _ => "hua",
                        };
                        (k, String::new(), None, 0.0)
                    };
                    draft_items.push(crate::jianying_draft::DraftItem {
                        kind: dk.into(),
                        text: dtext,
                        sta: c.sta,
                        end: c.end,
                        audio: daudio,
                        audio_dur: adur,
                    });
                }
                cursor += target;
            }
            if jy_like {
                let list = work.join("voice_list.txt");
                let mut cbuf = String::new();
                for f in &files {
                    cbuf.push_str(&format!("file '{}'\n", f.to_string_lossy().replace('\\', "/")));
                }
                tokio::fs::write(&list, cbuf).await.ok();
                let out = work.join("voice.wav");
                match sj_media::concat_videos(&ctx.tools.ffmpeg, &list, &out).await {
                    Ok(()) => {
                        voice_wav = Some(out);
                        voice_total = cursor;
                        segments = out_segments;
                        note4 = format!(
                            "{} 段配音（+{} 段原声/留白）· 配音轨 {:.1}s ↔ 原片 {:.1}s",
                            dub_ids.len(),
                            clips.len() - dub_ids.len(),
                            cursor,
                            info.duration
                        );
                        ctx.log("INFO", &format!("配音轨组装：{} 个音频块 → voice.wav（{:.2}s）", files.len(), cursor));
                    }
                    Err(e) => {
                        ctx.log("WARN", &format!("配音轨拼接失败，沿用原音轨：{e:#}"));
                        pieces.clear();
                        voice_total = 0.0;
                    }
                }
            } else {
                note4 = format!(
                    "{} 段配音（+{} 段原声/画面）· 直出版逐段渲染",
                    dub_ids.len(),
                    clips.len() - dub_ids.len()
                );
            }
        }
        timed("P4 配音", t, &note4);

        // ---- BGM（原版剪映版 ExportJianyingNewAsync：UseBgm 且曲库非空时，
        //      BgmIndex > 0 取曲库第 BgmIndex 首（1 基，越界则无 BGM）；BgmIndex == 0 走 AI 匹配 MatchBgmAsync）
        if jy_like {
            if job.jianying.use_bgm {
                let dir = if !ctx.cfg.bgm_dir.trim().is_empty() {
                    ctx.cfg.bgm_dir.clone()
                } else if let Some(bd) = ctx.cfg.base_data_dir() {
                    bd.join("JyBag").join("Bgm").to_string_lossy().to_string()
                } else {
                    String::new()
                };
                let bgms = list_bgm_dir(&dir);
                if bgms.is_empty() {
                    ctx.log("WARN", &format!("BGM 未找到：曲库目录 [{}] 里没有可用 mp3（已按原版静音处理）", dir));
                } else if job.jianying.bgm_index > 0 {
                    let idx = (job.jianying.bgm_index as usize) - 1;
                    if idx < bgms.len() {
                        let b = bgms[idx].path.clone();
                        ctx.log(
                            "INFO",
                            &format!(
                                "BGM：{}（原版曲库指定第 {} 首，音量 {:.1} dB）",
                                b.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default(),
                                job.jianying.bgm_index,
                                job.jianying.bgm_volume_db
                            ),
                        );
                        bgm_path = Some(b);
                    } else {
                        ctx.log("WARN", &format!("BGM 指定序号 {} 超出曲库 {} 首，本次无 BGM（原版同逻辑）", job.jianying.bgm_index, bgms.len()));
                    }
                } else {
                    let lines = narr_lines(&clips);
                    let slot = job.model_for("search_bg").unwrap_or_else(|| ctx.cfg.llm_model.clone());
                    match match_bgm_llm_lines(ctx.cfg, &slot, &lines, &bgms).await {
                        Ok(Some(b)) => {
                            ctx.log(
                                "INFO",
                                &format!(
                                    "BGM（AI 匹配）：{}（音量 {:.1} dB）",
                                    b.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default(),
                                    job.jianying.bgm_volume_db
                                ),
                            );
                            bgm_path = Some(b);
                        }
                        Ok(None) => {
                            ctx.log("WARN", "BGM AI 匹配失败，按原版回退曲库第一首");
                            bgm_path = bgms.first().map(|b| b.path.clone());
                        }
                        Err(e) => {
                            ctx.log("WARN", &format!("BGM AI 匹配失败（{e:#}），按原版回退曲库第一首"));
                            bgm_path = bgms.first().map(|b| b.path.clone());
                        }
                    }
                }
            }
        } else if task.use_bgm {
            if let Some(b) = pick_bgm(&ctx.cfg.bgm_dir) {
                bgm_path = Some(b);
            }
        }
    }

    // ---- P5 字幕文件
    let w = if info.width > 0 { info.width } else { 1080 };
    let h = if info.height > 0 { info.height } else { 1920 };
    let st = if jy_like {
        // 原版剪映草稿文本样式（见 draft_content.json 的 materials.texts）：
        //   font = C:/Windows/Fonts/msyh.ttc（常规、不加粗），size = 剪映字号（1 字号 ≈ 6px@1080p），
        //   白字 + 黑描边（border_width 0.06×字号），无阴影，定位 y = -0.73（画面下方）
        let unit = w.min(h) as f32 / 1080.0;
        // 原版 JianyingExportHelper.ResolveFontSizeByIndex：index>0 时字号 = index+4（5..=20），否则 12。
        // 配置里 SubFontSize=12 只是占位，原版实际写进草稿的是按索引解析出的 11。
        let jy_size: u32 = {
            let idx = job.jianying.sub_font_size_index;
            if idx > 0 {
                let n = idx + 4;
                if (5..=20).contains(&n) { n } else { 12 }
            } else if job.jianying.sub_font_size > 0 {
                job.jianying.sub_font_size
            } else {
                12
            }
        };
        let px = (jy_size as f32 * 6.0 * unit).round() as u32;
        SubStyle {
            font: "C:/Windows/Fonts/msyh.ttc".to_string(),
            size: jy_size,
            px_size: Some(px.max(18)),
            kw_font: "C:/Windows/Fonts/msyh.ttc".to_string(),
            kw_size: job.jianying.kw_font_size,
            text_color: job.jianying.sub_text_color.clone(),
            border_color: job.jianying.sub_border_color.clone(),
            kw_color: job.jianying.kw_text_color.clone(),
            kw_border: job.jianying.kw_border_color.clone(),
            play_w: w,
            play_h: h,
        }
    } else {
        SubStyle {
            font: sj_media::font_file(&task.sub_font_name),
            size: task.sub_font_size,
            px_size: None,
            kw_font: sj_media::font_file(&task.kw_font_name),
            kw_size: task.kw_font_size,
            text_color: task.sub_text_color.clone(),
            border_color: task.sub_border_color.clone(),
            kw_color: task.kw_text_color.clone(),
            kw_border: task.kw_border_color.clone(),
            play_w: w,
            play_h: h,
        }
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
    let out_path = if jy_like {
        out_dir.join(format!("{}_{}{}.mp4", stem, sj_core::timestamp(), tag))
    } else {
        // 原版 GetUniquePath：`<成片名>.mp4`，重名依次 `_2`、`_3`…
        let mut p = out_dir.join(format!("{stem}.mp4"));
        let mut k = 2;
        while p.exists() {
            p = out_dir.join(format!("{stem}_{k}.mp4"));
            k += 1;
        }
        p
    };
    let used: Encoder;
    // ---- 直出版（原版 QuChongZhiChu.RenderVideoAsync 独立管线，direct.rs）
    let direct_mode = !jy_like && !job.dedup_only && !direct_items.is_empty();
    if direct_no_rewrite {
        // 原版批量直出「不修改文案」：RenderVideoNoRewriteAsync —— fps 归一 + 扫光/画中画，音频直拷，
        // 不去重、不遮挡、不加字幕（其余 AI 步骤在上游 job.dedup_only 已跳过）
        let bitrate_k = probe_bitrate_k(&ctx.tools.ffprobe, input).await;
        let req = crate::direct::DirectReq {
            input,
            items: &[],
            width: info.width,
            height: info.height,
            fps: info.fps,
            has_audio: info.has_audio,
            bitrate_k,
            task: &direct_task,
            keywords: &[],
            huazi: &[],
            huazi_sfx: None,
            fonts_dir: None,
            bgm: None,
            work: &work,
            ffmpeg: &ctx.tools.ffmpeg,
            asr_url: ctx.cfg.asr_url(),
            asr_engine: &ctx.cfg.asr_engine,
            subtitle_source: &job.subtitle_source,
            zimu_api_key: &job.zimu_api_key,
            zimu_resource_id: &job.zimu_resource_id,
            upload_key: &job.upload_key,
            log: &|m: &str| ctx.log("INFO", m),
        };
        match crate::direct::render_no_rewrite(&req, info.duration).await {
            Ok(o) => {
                tokio::fs::copy(&o, &out_path).await
                    .with_context(|| format!("直出(不修改文案)成片复制失败：{} → {}", o.display(), out_path.display()))?;
                ctx.log("INFO", &format!("直出（不修改文案）：fps 归一 + 扫光/画中画，码率 {}k · 成片 {}", bitrate_k, out_path.display()));
                used = Encoder::X264;
                timed("P6 合成", t, &format!("{} · 直出版（不修改文案）", used.label()));
            }
            Err(e) => return Err(anyhow::anyhow!("直出（不修改文案）渲染失败：{e:#}")),
        }
    } else if direct_mode {
        let bitrate_k = probe_bitrate_k(&ctx.tools.ffprobe, input).await;
        let mut keywords: Vec<String> = job.jianying.keywords.clone();
        if direct_task.use_keyword && keywords.is_empty() {
            match extract_keywords_llm(ctx.cfg, &job.model_for("search_bg").unwrap_or_else(|| ctx.cfg.llm_model.clone()), &direct_items).await {
                Ok(k) if !k.is_empty() => {
                    ctx.log("INFO", &format!("AI 关键词 {} 个：{}", k.len(), k.join(" / ")));
                    keywords = k;
                }
                Ok(_) => ctx.log("INFO", "AI 关键词提取返回空，本次不做关键词高亮"),
                Err(e) => ctx.log("WARN", &format!("AI 关键词提取失败，本次不做关键词高亮：{e:#}")),
            }
        }
        let mut bgm: Option<PathBuf> = None;
        if direct_task.use_bgm {
            let dir = if !ctx.cfg.bgm_dir.trim().is_empty() {
                ctx.cfg.bgm_dir.clone()
            } else if let Some(bd) = ctx.cfg.base_data_dir() {
                bd.join("JyBag").join("Bgm").to_string_lossy().to_string()
            } else {
                String::new()
            };
            let bgms = list_bgm_dir(&dir);
            if bgms.is_empty() {
                ctx.log("WARN", &format!("BGM 未找到：曲库目录 [{}] 里没有可用 mp3，本次无 BGM", dir));
            } else {
                let slot = job.model_for("search_bg").unwrap_or_else(|| ctx.cfg.llm_model.clone());
                match match_bgm_llm(ctx.cfg, &slot, &direct_items, &bgms).await {
                    Ok(Some(p)) => {
                        ctx.log("INFO", &format!("BGM（AI 匹配）：{}", p.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default()));
                        bgm = Some(p);
                    }
                    Ok(None) => {
                        ctx.log("WARN", "BGM AI 匹配失败，按原版回退曲库第一首");
                        bgm = bgms.first().map(|b| b.path.clone());
                    }
                    Err(e) => {
                        ctx.log("WARN", &format!("BGM AI 匹配失败（{e:#}），按原版回退曲库第一首"));
                        bgm = bgms.first().map(|b| b.path.clone());
                    }
                }
            }
        }
        // 弹出花字 + 花字音效（原版 QuChongZhiChu L2865-2875：LoadHuaziTemplates → 首条带 mp3 的模板当音效，
        // MatchHuaziAsync(fontMode=0, timeRangeMode=2, endPaddingMs=0)，模型槽位 SearchAudio → search_bg）
        let mut huazi: Vec<crate::direct::HuaziItem> = Vec::new();
        let mut huazi_sfx: Option<PathBuf> = None;
        let mut fonts_dir: Option<PathBuf> = None;
        if let Some(bag) = ctx.cfg.base_data_dir().map(|d| d.join("JyBag")) {
            fonts_dir = Some(bag.join("Font"));
            if direct_task.use_huazi {
                let templates = crate::huazi::load_templates(&bag);
                if templates.is_empty() {
                    ctx.log("WARN", &format!("弹出花字：资源包 [{}] 里没有可用模板（tanchuhuazi.json），跳过花字", bag.display()));
                } else {
                    huazi_sfx = crate::huazi::first_sfx(&templates);
                    let fonts = crate::huazi::load_fonts(&bag);
                    let slot = job.model_for("search_bg").unwrap_or_else(|| ctx.cfg.llm_model.clone());
                    match crate::huazi::match_huazi(ctx.cfg, &slot, &direct_items, &templates, &fonts).await {
                        Ok(v) if !v.is_empty() => {
                            ctx.log("INFO", &format!("AI 弹出花字 {} 个：{}", v.len(), v.iter().map(|h| h.text.as_str()).collect::<Vec<_>>().join(" / ")));
                            huazi = v;
                        }
                        Ok(_) => ctx.log("INFO", "AI 花字匹配返回空，本次无弹出花字"),
                        Err(e) => ctx.log("WARN", &format!("AI 花字匹配失败，本次无弹出花字：{e:#}")),
                    }
                }
            }
        } else if direct_task.use_huazi {
            ctx.log("WARN", "弹出花字：未找到资源包目录（BaseData/JyBag），跳过花字");
        }
        let req = crate::direct::DirectReq {
            input,
            items: &direct_items,
            width: info.width,
            height: info.height,
            fps: info.fps,
            has_audio: info.has_audio,
            bitrate_k,
            task: &direct_task,
            keywords: &keywords,
            huazi: &huazi,
            huazi_sfx: huazi_sfx.as_deref(),
            fonts_dir: fonts_dir.as_deref(),
            bgm: bgm.as_deref(),
            work: &work,
            ffmpeg: &ctx.tools.ffmpeg,
            asr_url: ctx.cfg.asr_url(),
            asr_engine: &ctx.cfg.asr_engine,
            subtitle_source: &job.subtitle_source,
            zimu_api_key: &job.zimu_api_key,
            zimu_resource_id: &job.zimu_resource_id,
            upload_key: &job.upload_key,
            log: &|m: &str| ctx.log("INFO", m),
        };
        let r = crate::direct::render(&req).await;
        match r {
            Ok(render_out) => {
                tokio::fs::copy(&render_out, &out_path).await
                    .with_context(|| format!("直出版成片复制失败：{} → {}", render_out.display(), out_path.display()))?;
                ctx.log("INFO", &format!("直出版成片：{}（{} 段 · 码率 {}k · 关键词 {} 个 · 花字 {} 个 · BGM {}）",
                    out_path.display(), direct_items.len(), bitrate_k, keywords.len(), huazi.len(), if bgm.is_some() { "有" } else { "无" }));
                used = Encoder::X264;
                timed("P6 合成", t, &format!("{} · 直出版（原版算法）", used.label()));
            }
            Err(e) => return Err(anyhow::anyhow!("直出版渲染失败：{e:#}")),
        }
    } else {
    // 原版剪映版流程：画面只做原片 + 三档变速 + 字幕 + BGM + 配音，不做任何画面扰动/遮挡
    if jy_like && (task.mask_original || task.dedup_visual() || task.use_pip_mask || task.use_sweep_light) {
        ctx.log("INFO", "二创去重按原版剪映版参数出片：忽略去重扰动/遮挡原字幕/画中画/扫光开关，画面保持原片");
    }
    let fx_on = !jy_like;
    // 二创去重固定用 libx264 medium crf18（与之前原版成片同一档画质）；
    // NVENC/QSV/AMF 在低显存机器上画质发糊，且原版草稿的画面质感是按源片原样保留的
    let enc = if jy_like {
        Encoder::X264
    } else {
        sj_media::Encoder::from_name(&job.encoder).unwrap_or(ctx.tools.encoder)
    };
    let pip = if fx_on && task.use_pip_mask {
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
    let mask = if fx_on && task.mask_original {
        Some(MaskSpec { x: 0, y: (h as f32 * 0.78) as u32, w, h: (h as f32 * 0.22) as u32, blur: task.mask_blur })
    } else {
        None
    };
// 配音轨总长：P4 组装时已按片段目标时长累加（voice_total），不再靠文件大小反推
    // （concat 出来的 wav 头长度不固定，44 字节假设会偏几毫秒；拿不到才退回文件尺寸估算）。
    let voice_dur = if voice_total > 0.1 {
        Some(voice_total)
    } else {
        voice_wav.as_ref().and_then(|v| {
            std::fs::metadata(v).ok().map(|m| (m.len().saturating_sub(44)) as f64 / 48000.0)
        })
    };
    // 逐段画面映射（原版 ExportJianYing.CalculateSubSegments）：
    // 片段表里每段都有「源区间 + 目标时长」，按原版三档（0.8~1.2 变速 / >1.2 居中裁 / <0.8 借停顿放慢）
    // 逐段落点后首尾相接 —— 成片总长 = Σ 目标时长，画面与配音天然同长，不再整片裁尾。
    let timeline = if job.decode_gpu {
        // setpts/fps 是 CPU 滤镜，GPU 解码时帧还在显存里接不上去；宁可退化成整片铺，
        // 也不能让日志说"已逐段映射"而实际没映射（静默不一致比慢更糟）。
        if voice_wav.is_some() {
            ctx.log("WARN", "开启 GPU 解码时不支持逐段画面映射，本片退回整片铺（关闭 GPU 解码即可启用）");
        }
        None
    } else if voice_wav.is_some() && pieces.len() >= 2 {
        match crate::timeline::build_pieces(&pieces, info.duration) {
            Some(tl) => {
                let (smin, p50, smax, _, _) = tl.speed_stats();
                let dst_total = tl.blocks.last().map(|b| b.dst_end).unwrap_or(0.0);
                let mut n_speed = 0usize;
                let mut n_cut = 0usize;
                let mut n_slow = 0usize;
                let mut n_raw = 0usize;
                for p in &pieces {
                    match p.target {
                        None => {}
                        Some(t) => {
                            let raw = (p.end - p.sta) / t.max(0.05);
                            if raw > 1.2 {
                                n_cut += 1;
                            } else if raw < 0.8 {
                                n_slow += 1;
                            } else {
                                n_speed += 1;
                            }
                            n_raw += 1;
                        }
                    }
                }
                ctx.log(
                    "INFO",
                    &format!(
                        "画面逐段映射：{} 个片段（配音 {} 段 / 字幕 {} 块）→ {} 个时间轴块，平均 {:.3} 倍速（原片 {:.2}s → 成片 {:.2}s）",
                        pieces.len(),
                        n_raw,
                        segments.len(),
                        tl.blocks.len(),
                        tl.avg,
                        info.duration,
                        dst_total
                    ),
                );
                ctx.log(
                    "INFO",
                    &format!(
                        "原版三档：直接变速 {} 段 · 居中裁(>1.2→原速) {} 段 · 放慢/借停顿(<0.8) {} 段；实际倍速 最慢 {:.3} / 中位 {:.3} / 最快 {:.3}",
                        n_speed, n_cut, n_slow, smin, p50, smax
                    ),
                );
                ctx.log("INFO", &format!("映射表达式 {} 字符（ffmpeg 表达式上限实测约 90 块，超了会聚成粗块）", tl.expr.len()));
                // 落盘对齐表，方便拿具体数字核验画面切点对不对
                let tsv = work.join("align.tsv");
                let mut s = String::new();
                s.push_str("# 片段表（源区间 + 目标时长）\nidx\tsta\tend\ttarget\n");
                for (i, p) in pieces.iter().enumerate() {
                    s.push_str(&format!(
                        "{}\t{:.3}\t{:.3}\t{}\n",
                        i,
                        p.sta,
                        p.end,
                        p.target.map(|t| format!("{t:.3}")).unwrap_or_else(|| "原速".into())
                    ));
                }
                s.push_str("# 时间轴块\nidx\tsrc_start\tsrc_end\tsrc_len\tdst_start\tdst_end\tdst_len\tspeed\n");
                for (i, b) in tl.blocks.iter().enumerate() {
                    s.push_str(&format!(
                        "{}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\n",
                        i,
                        b.src_start,
                        b.src_end,
                        b.src_len(),
                        b.dst_start,
                        b.dst_end,
                        b.dst_len(),
                        b.speed()
                    ));
                }
                s.push_str("# 字幕段（成片时间轴）\nidx\tstart\tend\ttext\n");
                for (i, sg) in segments.iter().enumerate() {
                    s.push_str(&format!("{}\t{:.3}\t{:.3}\t{}\n", i, sg.start, sg.end, sg.text));
                }
                if std::fs::write(&tsv, s).is_ok() {
                    ctx.log("INFO", &format!("对齐表已写：{}", tsv.display()));
                }
                Some(tl.expr)
            }
            None => {
                ctx.log("WARN", "画面逐段映射不可用（有效块不足 2 个），本片退回整片铺");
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
            "画面收尾：逐段映射后成片长度 = Σ 片段目标时长，末帧与最后一段配音同时结束（不再整体裁尾）",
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
    // 混音参数：原版剪映草稿里 解说音量 = 1.0、BGM 音量 = 10^(BgmVolumeDb/20)（-14.56dB ≈ 0.187）
    let (voice_vol, bgm_vol) = if jy_like {
        (1.0f32, 10f32.powf(job.jianying.bgm_volume_db / 20.0))
    } else {
        (task.voice_volume, task.bgm_volume)
    };
    // 总开关 use_dedup 必须生效：关掉就一点画面都不动；二创去重按原版剪映版不做去重扰动
    let dedup_flags = if fx_on && task.dedup_visual() {
        DedupFlags {
            scale: task.dedup_scale,
            rotate: task.dedup_rotate,
            flip: task.dedup_flip,
            brightness: task.dedup_brightness,
            contrast: task.dedup_contrast,
            sharpen: task.dedup_sharpen,
        }
    } else {
        DedupFlags::default()
    };
    let sweep_spec = if fx_on && task.use_sweep_light {
        Some(SweepSpec { transparency: task.sweep_transparency, speed: task.sweep_speed, width: task.sweep_width })
    } else {
        None
    };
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
        dedup: dedup_flags,
        sweep: sweep_spec,
        pip,
        mask,
        voice_volume: voice_vol,
        bgm_volume: bgm_vol,
        duration: info.duration,
        trim_to_audio: voice_wav.is_some() && !task.keep_original,
        cut_at,
        timeline: timeline.clone(),
        fps: info.fps,
        hq: jy_like,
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
    used = match r {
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
                dedup: dedup_flags,
                sweep: sweep_spec,
                pip,
                mask,
                voice_volume: voice_vol,
                bgm_volume: bgm_vol,
                duration: info.duration,
                trim_to_audio: voice_wav.is_some() && !task.keep_original,
                cut_at,
                timeline: timeline.clone(),
                fps: info.fps,
                hq: jy_like,
            };
            p2.decode_gpu = false;
            let a2 = sj_media::build_plan_args(&p2);
            sj_media::run_ffmpeg(&ctx.tools.ffmpeg, &a2, cut_at.unwrap_or(info.duration), |_| {}).await?;
            Encoder::X264
        }
    };
    timed("P6 合成", t, &format!("{} · {}", used.label(), if ass.is_some() { "字幕已烧制" } else { "无字幕" }));
    } // end 剪映版 P6

    // ---- P7 标题 + 封面
    let mut covers: Vec<String> = Vec::new();
    if !job.dedup_only && (task.auto_title || task.auto_cover) {
        ctx.stage("P7 标题封面", 0.0);
        ctx.check()?;
        let t = Instant::now();
        if task.auto_title && !script.is_empty() {
            let t_model = job.model_for("script").unwrap_or_else(|| ctx.cfg.llm_model.clone());
            match gen_title(ctx.cfg, &t_model, &script, task.title_from_content).await {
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
        if task.auto_cover && covers.is_empty()
            && frame_ok {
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
        timed("P7 标题封面", t, &format!("标题 {} · 封面 {} 张", if title.is_empty() { "无" } else { "已生成" }, covers.len()));
    }

    // ---- P8 剪映草稿（原版 ExportJianYing.Export：真实剪映草稿，不再是手写伪 JSON）
    let mut draft_path = String::new();
    if job.export_jianying && !job.dedup_only && !jy_like {
        ctx.log("INFO", "直出版不导出剪映草稿（原版 QuChongZhiChu 直出成片，草稿只在剪映版导出）");
    }
    if job.export_jianying && !job.dedup_only && jy_like {
        ctx.stage("P8 剪映草稿", 0.0);
        ctx.check()?;
        let t = Instant::now();
        if draft_items.is_empty() {
            ctx.log("WARN", "剪映草稿未导出：没有可用的片段（配音/原声装配未成功）");
            timed("P8 剪映草稿", t, "跳过");
        } else {
            let root = if job.jianying.jianying_dir.trim().is_empty() {
                sj_core::data_dir().join("jianying")
            } else {
                PathBuf::from(job.jianying.jianying_dir.trim())
            };
            let prefix = if job.profile.contains("jianying") { "QuChongJianYing" } else { "QuChongZhiChu" };
            // 原版 FinalizeAndExportAsync：勾了自动标题 → 草稿名 = CleanFileName(AI 标题)；
            // 否则草稿名 = BuildDefaultDraftName() + "_" + yyyyMMdd_HHmmss
            let dname = if task.auto_title && !title.trim().is_empty() {
                jy_clean_file_name(&title)
            } else {
                let base = jy_clean_file_name(&stem);
                let base = if base.is_empty() { "video".to_string() } else { base };
                let nanos = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos() as u64)
                    .unwrap_or(0);
                format!("{}_{}_{:06x}", prefix, base, nanos & 0xFF_FFFF)
            };
            let (bgm_arg, bgm_dur) = match bgm_path.as_deref() {
                Some(b) => match sj_media::probe(&ctx.tools.ffprobe, b) {
                    Ok(i) if i.duration > 0.0 => (Some(b), i.duration),
                    _ => {
                        ctx.log("WARN", &format!("BGM 时长探测失败，草稿不带 BGM：{}", b.display()));
                        (None, 0.0)
                    }
                },
                None => (None, 0.0),
            };
            let dv = crate::jianying_draft::DraftVideo {
                path: input.to_string_lossy().to_string(),
                width: info.width,
                height: info.height,
                duration: info.duration,
            };
            // 原版 ExportJianyingNewAsync：`if (cfg.UseKeyword && cfg.UsePackaging) exportConfig.Keywords =
            // await ExtractKeywordsAsync(pipeiPath)` —— 走 AI 关键词提取（模型槽位 SearchAudio），
            // 失败/空与原版一致 = 关键词清空（草稿不做关键词高亮）；未开包装则沿用设置里手填的关键词。
            let mut jy_cfg = job.jianying.clone();
            if jy_cfg.use_keyword && jy_cfg.use_packaging {
                let lines: Vec<(usize, String, f64)> = draft_items
                    .iter()
                    .enumerate()
                    .filter(|(_, it)| it.kind == "narration" && !it.text.trim().is_empty())
                    .take(30)
                    .map(|(i, it)| (i, it.text.trim().to_string(), 0.0))
                    .collect();
                let slot = job.model_for("search_bg").unwrap_or_else(|| ctx.cfg.llm_model.clone());
                match extract_keywords_llm_lines(ctx.cfg, &slot, &lines).await {
                    Ok(k) if !k.is_empty() => {
                        ctx.log("INFO", &format!("AI 关键词 {} 个：{}", k.len(), k.join(" / ")));
                        jy_cfg.keywords = k;
                    }
                    Ok(_) => {
                        ctx.log("INFO", "AI 关键词提取返回空，草稿不做关键词高亮（原版同逻辑）");
                        jy_cfg.keywords = Vec::new();
                    }
                    Err(e) => {
                        ctx.log("WARN", &format!("AI 关键词提取失败，草稿不做关键词高亮（原版同逻辑）：{e:#}"));
                        jy_cfg.keywords = Vec::new();
                    }
                }
            }
            // 原版 ExportJianyingNewAsync → JianyingExportHelper.MatchHuaziFromConfigAsync：
            // UseHuazi 且启用包装时用 AI 匹配花字（模板 tanchuhuazi.json + 字体 font.json）
            let bag_path = ctx.cfg.base_data_dir().map(|d| d.join("JyBag"));
            let bag_ref: Option<&Path> = bag_path.as_deref().filter(|p| p.is_dir());
            let mut jy_huazi: Vec<crate::huazi::HuaziMatched> = Vec::new();
            if jy_cfg.use_huazi && jy_cfg.use_packaging {
                match bag_ref {
                    Some(bag) => {
                        let templates = crate::huazi::load_templates(bag);
                        if templates.is_empty() {
                            ctx.log("WARN", &format!("弹出花字：资源包 [{}] 里没有可用模板（tanchuhuazi.json），跳过花字", bag.display()));
                        } else {
                            let fonts = crate::huazi::load_font_items(bag);
                            let slot = job.model_for("search_bg").unwrap_or_else(|| ctx.cfg.llm_model.clone());
                            match crate::huazi::match_huazi_jianying(
                                ctx.cfg,
                                &slot,
                                &draft_items,
                                &templates,
                                &fonts,
                                bag,
                                jy_cfg.huazi_font_index as i32,
                                jy_cfg.huazi_time_index as i32,
                                jy_cfg.end_padding_ms as i32,
                            )
                            .await
                            {
                                Ok(items) => {
                                    ctx.log(
                                        "INFO",
                                        &format!(
                                            "弹出花字 {} 个（剪映草稿花字+音效轨 · 字体选择 {} · 时间范围 {}）",
                                            items.len(),
                                            jy_cfg.huazi_font_index,
                                            jy_cfg.huazi_time_index
                                        ),
                                    );
                                    jy_huazi = items;
                                }
                                Err(e) => ctx.log("WARN", &format!("弹出花字匹配失败：{e:#}")),
                            }
                        }
                    }
                    None => ctx.log("WARN", "弹出花字：未找到资源包目录（BaseData/JyBag），跳过花字"),
                }
            }
            // 原版 AutoCoverCheckBox：自动封面 → GenerateCoverVideoAsync（AI 封面 → 首帧底图 → cover.mp4）
            // 生成的封面视频由草稿主视频轨最前面一段播放（ExportJianYing 的 coverVideoPath）
            let mut cover_video_path: Option<PathBuf> = None;
            let mut cover_video_dur = 0.0f64;
            if task.auto_cover {
                let tc = Instant::now();
                let title_for_cover = if title.trim().is_empty() { stem.clone() } else { title.clone() };
                match make_jianying_cover_video(ctx, task, input, &title_for_cover, info.width, info.height, &work, &stem).await {
                    Ok(p) => {
                        let d = sj_media::probe(&ctx.tools.ffprobe, &p).map(|i| i.duration).unwrap_or(0.0);
                        ctx.log(
                            "INFO",
                            &format!("剪映版封面视频已生成：{}（{:.2}s · {:.1}s）", p.display(), d, tc.elapsed().as_secs_f32()),
                        );
                        cover_video_path = Some(p);
                        cover_video_dur = d;
                    }
                    Err(e) => ctx.log("WARN", &format!("封面视频生成失败/被跳过：{e:#}")),
                }
            }
            let req = crate::jianying_draft::DraftReq {
                root: &root,
                name: &dname,
                cfg: &jy_cfg,
                items: &draft_items,
                video: &dv,
                item_videos: None,
                bgm: bgm_arg,
                bgm_dur,
                cover_jpg: None,
                ffmpeg: &ctx.tools.ffmpeg,
                ffprobe: &ctx.tools.ffprobe,
                bag: bag_ref,
                huazi: &jy_huazi,
                cover_video: cover_video_path.as_deref(),
                cover_dur: cover_video_dur,
            };
            match crate::jianying_draft::export(&req) {
                Ok(p) => {
                    draft_path = p.to_string_lossy().to_string();
                    ctx.log(
                        "INFO",
                        &format!(
                            "剪映草稿已导出：{}（{} 段 · BGM {} · EndPaddingMs {}）",
                            p.display(),
                            draft_items.len(),
                            if bgm_path.is_some() { "有" } else { "无" },
                            job.jianying.end_padding_ms
                        ),
                    );
                    timed("P8 剪映草稿", t, &format!("{}", p.display()))
                }
                Err(e) => {
                    ctx.log("WARN", &format!("剪映草稿失败：{e:#}"));
                    timed("P8 剪映草稿", t, "失败");
                }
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
        srt_json: srt_json_out,
        gaixie_json: gaixie_json_out,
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

fn collect_bgm(d: &Path, out: &mut Vec<PathBuf>, depth: usize) {
    if depth > 3 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(d) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect_bgm(&p, out, depth + 1);
        } else if p
            .extension()
            .map(|x| matches!(x.to_string_lossy().to_lowercase().as_str(), "mp3" | "wav" | "m4a" | "aac" | "flac"))
            .unwrap_or(false)
        {
            // 小于约 10 秒的曲子不用（与原版一致）
            if std::fs::metadata(&p).map(|m| m.len() > 60_000).unwrap_or(false) {
                out.push(p);
            }
        }
    }
}

// ---------------------------------------------------------------- 直出版辅助（原版 JianyingExportHelper / ComputeBitrate）

/// 原版 ComputeBitrate：ffprobe format=bit_rate → kbps，探测失败/unparse 返回 4000
async fn probe_bitrate_k(ffprobe: &Path, input: &Path) -> u32 {
    let out = tokio::process::Command::new(ffprobe)
        .args(["-v", "error", "-show_entries", "format=bit_rate", "-of", "csv=p=0"])
        .arg(input)
        .output()
        .await;
    if let Ok(o) = out {
        let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
        if let Ok(v) = s.parse::<f64>() {
            let k = (v / 1000.0).round() as u32;
            if k > 0 {
                return k;
            }
        }
    }
    4000
}

/// 原版 JianyingExportHelper.CleanJson：去掉 ```json 围栏并截取第一个 { 或 [
fn clean_json(raw: &str) -> String {
    let mut t = raw.trim().to_string();
    if t.starts_with("```") {
        if let Some(p) = t.find('\n') {
            t = t[p + 1..].to_string();
        }
        if let Some(p) = t.rfind("```") {
            t.truncate(p);
        }
    }
    let t = t.trim();
    let start = t.find(['{', '[']);
    let end = t.rfind(['}', ']']);
    match (start, end) {
        (Some(a), Some(b)) if b >= a => t[a..=b].to_string(),
        _ => t.to_string(),
    }
}

/// (id, text, 时长s) —— 原版 pipei 列表里参与 AI 关键词/BGM 的解说行
fn narr_lines(clips: &[crate::clips::Clip]) -> Vec<(usize, String, f64)> {
    clips
        .iter()
        .enumerate()
        .filter(|(_, c)| c.dubbed() && !c.text.trim().is_empty())
        .map(|(i, c)| (i, c.text.trim().to_string(), c.dur()))
        .collect()
}

/// 原版 JianyingExportHelper.ExtractKeywordsAsync（模型槽位 SearchAudio → Rust `search_bg`）
async fn extract_keywords_llm(cfg: &sj_core::Config, model: &str, items: &[crate::direct::DirectItem]) -> Result<Vec<String>> {
    let lines: Vec<(usize, String, f64)> = items
        .iter()
        .enumerate()
        .filter(|(_, it)| it.kind == "narration" && !it.text.trim().is_empty())
        .take(30)
        .map(|(i, it)| (i, it.text.trim().to_string(), it.audio_dur))
        .collect();
    extract_keywords_llm_lines(cfg, model, &lines).await
}

pub(crate) async fn extract_keywords_llm_lines(cfg: &sj_core::Config, model: &str, lines: &[(usize, String, f64)]) -> Result<Vec<String>> {
    let narr: Vec<&(usize, String, f64)> = lines.iter().filter(|(_, t, _)| !t.trim().is_empty()).take(30).collect();
    if narr.is_empty() {
        return Ok(Vec::new());
    }
    let arr: Vec<serde_json::Value> = narr.iter().map(|(i, t, _)| serde_json::json!({"id": i, "text": t.trim()})).collect();
    let script_json = serde_json::to_string(&arr).unwrap_or_else(|_| "[]".into());
    let prompt = "你是一个关键词提取工具。从以下解说字幕中识别出关键词（重要的名词、人名、地名、专业术语、数字、关键动作等）。\n提取规则:\n1. 关键词应该是字幕中具有高信息价值的词或短语\n2. 每段字幕提取0-3个关键词\n3. 重复出现的关键词只保留一个\n4. 返回格式为JSON数组: [\"关键词1\", \"关键词2\", ...]\n5. 只返回JSON数组，不要任何其它内容。\n\n解说字幕数据：\n".to_string() + &script_json;
    let o = sj_ai::ChatOpts {
        base: cfg.llm_base.clone(),
        key: cfg.llm_key.clone(),
        model: if model.trim().is_empty() { cfg.llm_model.clone() } else { model.to_string() },
        system: "你是一个关键词提取工具。只返回 JSON 数组。".into(),
        user: prompt,
        temperature: 0.2,
    };
    let raw = sj_ai::chat(&o).await?;
    let c = clean_json(&raw);
    let kw: Vec<String> = serde_json::from_str(&c).unwrap_or_default();
    Ok(kw.into_iter().filter(|s| !s.trim().is_empty()).collect())
}

/// BGM 曲库条目（原版 BgmExportItem）
pub struct BgmEntry {
    pub id: i32,
    pub kind: String,
    pub name: String,
    pub path: PathBuf,
}

/// 枚举 BGM 曲库（目录名当类型/名称）
pub(crate) fn list_bgm_dir(dir: &str) -> Vec<BgmEntry> {
    let d = if dir.trim().is_empty() {
        sj_core::data_dir().join("bgm")
    } else {
        PathBuf::from(dir)
    };
    let mut list: Vec<PathBuf> = Vec::new();
    collect_bgm(&d, &mut list, 0);
    list.sort();
    list.into_iter()
        .enumerate()
        .map(|(i, p)| {
            let name = p.file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
            let kind = p.parent().and_then(|x| x.file_name()).map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
            BgmEntry { id: (i + 1) as i32, kind, name, path: p }
        })
        .collect()
}

/// 原版 JianyingExportHelper.MatchBgmAsync（模型槽位 SearchAudio → Rust `search_bg`）
async fn match_bgm_llm(cfg: &sj_core::Config, model: &str, items: &[crate::direct::DirectItem], bgms: &[BgmEntry]) -> Result<Option<PathBuf>> {
    let lines: Vec<(usize, String, f64)> = items
        .iter()
        .enumerate()
        .filter(|(_, it)| it.kind == "narration" && !it.text.trim().is_empty())
        .map(|(i, it)| (i, it.text.trim().to_string(), it.audio_dur))
        .collect();
    match_bgm_llm_lines(cfg, model, &lines, bgms).await
}

pub(crate) async fn match_bgm_llm_lines(cfg: &sj_core::Config, model: &str, lines: &[(usize, String, f64)], bgms: &[BgmEntry]) -> Result<Option<PathBuf>> {
    let mut accumulated = 0.0f64;
    let mut selected: Vec<serde_json::Value> = Vec::new();
    for (i, text, dur) in lines {
        if text.trim().is_empty() {
            continue;
        }
        if accumulated >= 60.0 {
            break;
        }
        selected.push(serde_json::json!({"id": i, "text": text.trim()}));
        accumulated += *dur;
    }
    let script_json = serde_json::to_string(&selected).unwrap_or_else(|_| "[]".into());
    let bgm_json = serde_json::to_string(&bgms.iter().map(|b| serde_json::json!({"bgm_id": b.id, "type": b.kind, "name": b.name})).collect::<Vec<_>>()).unwrap_or_else(|_| "[]".into());
    let prompt = "你是专业的短视频背景音乐(BGM)匹配师。请根据解说脚本的内容与情绪基调，从下方BGM背景音乐列表里挑选最合适的一首作为背景音乐。\n\n选择要求：\n1. 只能从给定列表中选择，返回的 bgm_id 必须与列表里的编号完全一致\n2. 根据解说内容的情绪（如紧张、悬疑、温情、搞笑、激昂、悲伤、中性等）与节奏来匹配\n3. 只返回一个JSON对象，格式为：{\"bgm_id\": 编号}\n4. 不要输出任何解释、注释或多余文字，只要这个JSON对象\n\n【输入数据】\n\n1. 解说脚本数据：\n".to_string() + &script_json + "\n\n2. BGM背景音乐列表：\n" + &bgm_json;
    let o = sj_ai::ChatOpts {
        base: cfg.llm_base.clone(),
        key: cfg.llm_key.clone(),
        model: if model.trim().is_empty() { cfg.llm_model.clone() } else { model.to_string() },
        system: "你是专业的短视频背景音乐(BGM)匹配师。只返回 JSON 对象。".into(),
        user: prompt,
        temperature: 0.2,
    };
    let raw = sj_ai::chat(&o).await?;
    let v: serde_json::Value = serde_json::from_str(&clean_json(&raw))?;
    let id = v.get("bgm_id").and_then(|x| x.as_i64()).unwrap_or(-1) as i32;
    if let Some(b) = bgms.iter().find(|b| b.id == id) {
        return Ok(Some(b.path.clone()));
    }
    Ok(bgms.first().map(|b| b.path.clone()))
}

// ---------------------------------------------------------------- 剪映版封面视频（原版 QuChongJianYing.GenerateCoverVideoAsync）

/// 原版 `CleanFileName`：去 `#话题`、去空白（含全角空格）、去文件名非法字符、去控制符
fn jy_clean_file_name(name: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in name.chars() {
        if c == '#' {
            in_tag = true;
            continue;
        }
        if in_tag {
            if c.is_whitespace() {
                in_tag = false;
            }
            continue;
        }
        if c.is_whitespace() || c == '\u{3000}' || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c.is_control() {
            continue;
        }
        out.push(c);
    }
    out
}

/// 原版 `StripPunctuation`：去掉标点/空白，再去掉引号括号
fn jy_strip_punctuation(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        let drop_first = matches!(c, '，' | '。' | '！' | '？' | '、' | '；' | '：' | ',' | '.' | '!' | '?' | ';' | ':' | '…' | '~' | '～')
            || c.is_whitespace()
            || c == '\u{3000}';
        if drop_first {
            continue;
        }
        out.push(c);
    }
    out.chars()
        .filter(|c| !matches!(c, '“' | '”' | '‘' | '’' | '"' | '\'' | '《' | '》' | '【' | '】' | '（' | '）' | '(' | ')' | '[' | ']'))
        .collect()
}

/// 原版 `TextVisualLength`：ASCII 非空白 0.55 / ASCII 空白 0.2 / 非 ASCII 1.0
fn jy_text_visual_length(text: &str) -> f64 {
    let mut n = 0.0f64;
    for c in text.chars() {
        if (c as u32) <= 0x7f {
            n += if c.is_whitespace() { 0.2 } else { 0.55 };
        } else {
            n += 1.0;
        }
    }
    n
}

/// 原版 `ApplyLetterSpacing`：非空白字符之间插 U+2009（thin space）
fn jy_apply_letter_spacing(text: &str) -> String {
    let mut sb = String::new();
    let mut prev_visible = false;
    for c in text.chars() {
        if c.is_whitespace() {
            sb.push(c);
            prev_visible = false;
            continue;
        }
        if prev_visible {
            sb.push('\u{2009}');
        }
        sb.push(c);
        prev_visible = true;
    }
    sb
}

/// 原版 `BuildCoverDrawText`：首帧底图封面上的标题 drawtext（白字黑边、微软雅黑、字间距、偏上居中偏左）
fn jy_build_cover_draw_text(title: &str, w: u32, h: u32, work: &Path) -> String {
    let text = jy_strip_punctuation(title);
    if text.is_empty() {
        return String::new();
    }
    let wf = w as f64;
    let hf = h as f64;
    let num = ((wf * 0.05) as i64).max(24) as f64;
    let visible = text.chars().filter(|c| !c.is_whitespace()).count() as f64;
    let mut visual = jy_text_visual_length(&text) + (visible - 1.0).max(0.0) * 0.2;
    if visual < 1.0 {
        visual = 1.0;
    }
    let mut fs = ((wf - 2.0 * num) / visual).round() as i64;
    fs = fs.clamp(28, 220);
    let mut y = (hf - fs as f64 * 1.35) / 2.0 - hf * 0.04;
    if y < 0.0 {
        y = 0.0;
    }
    let contents = jy_apply_letter_spacing(&text);
    let tf = work.join("cover_title.txt");
    if tokio_block_write(&tf, &contents).is_err() {
        return String::new();
    }
    let arg = tf.to_string_lossy().replace('\\', "/").replace(':', "\\:");
    let font_file = "C:/Windows/Fonts/msyh.ttc".replace(':', "\\:");
    format!(
        "drawtext=fontfile='{}':textfile='{}':fontsize={}:fontcolor=0xFFFFFF:borderw={}:bordercolor=0x000000:x={}:y={}",
        font_file,
        arg,
        fs,
        (fs / 16).max(2),
        num as i64,
        y.round() as i64
    )
}

fn tokio_block_write(p: &Path, s: &str) -> std::io::Result<()> {
    std::fs::write(p, s.as_bytes())
}

/// 原版 `GenerateCoverFromFrameAsync`：首帧按视频尺寸 scale+pad，再叠标题
async fn jy_cover_from_frame(ffmpeg: &Path, video: &Path, title: &str, w: u32, h: u32, work: &Path) -> Result<PathBuf> {
    let cover = work.join("cover.jpg");
    let mut vf = format!(
        "scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2"
    );
    let draw = jy_build_cover_draw_text(title, w, h, work);
    if !draw.is_empty() {
        vf = format!("{vf},{draw}");
    }
    let args: Vec<String> = vec![
        "-y".into(),
        "-i".into(),
        video.to_string_lossy().to_string(),
        "-vf".into(),
        vf,
        "-frames:v".into(),
        "1".into(),
        "-q:v".into(),
        "2".into(),
        cover.to_string_lossy().to_string(),
    ];
    sj_media::run_ffmpeg(ffmpeg, &args, 1.0, |_| {}).await.context("首帧底图封面生成失败")?;
    Ok(cover)
}

/// 原版 `ConvertCoverToVideoAsync`：静态封面 → 30fps 单帧 cover.mp4
async fn jy_cover_to_video(ffmpeg: &Path, cover_jpg: &Path, w: u32, h: u32, work: &Path) -> Result<PathBuf> {
    let out = work.join("cover.mp4");
    let vf = format!("scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2");
    let args: Vec<String> = vec![
        "-y".into(),
        "-loop".into(),
        "1".into(),
        "-i".into(),
        cover_jpg.to_string_lossy().to_string(),
        "-frames:v".into(),
        "1".into(),
        "-r".into(),
        "30".into(),
        "-vf".into(),
        vf,
        "-c:v".into(),
        "libx264".into(),
        "-pix_fmt".into(),
        "yuv420p".into(),
        "-an".into(),
        out.to_string_lossy().to_string(),
    ];
    sj_media::run_ffmpeg(ffmpeg, &args, 1.0, |_| {}).await.context("生成封面视频失败")?;
    Ok(out)
}

/// 原版 `GenerateCoverVideoAsync`：AI 封面（首帧参考/仅标题）→ 失败回退首帧底图 → 转 cover.mp4
#[allow(clippy::too_many_arguments)]
async fn make_jianying_cover_video(
    ctx: &Ctx2<'_>,
    task: &sj_core::TaskSettings,
    input: &Path,
    title: &str,
    w: u32,
    h: u32,
    work: &Path,
    stem: &str,
) -> Result<PathBuf> {
    let (cw, ch) = (if w % 2 != 0 { w + 1 } else { w }.max(2), if h % 2 != 0 { h + 1 } else { h }.max(2));
    let ratio = if cw >= ch { "16:9" } else { "9:16" };
    let mut cover_jpg: Option<PathBuf> = None;
    if task.cover_title_only_ai || task.cover_ai {
        let use_ref = task.cover_ai && !task.cover_title_only_ai;
        let frame = work.join("jy_cover_frame.jpg");
        let frame_ok = sj_media::extract_frame(&ctx.tools.ffmpeg, input, 1.0, &frame).await.is_ok();
        let mut tmp_covers: Vec<String> = Vec::new();
        let ai_dir = work.join("jy_cover_ai");
        let _ = std::fs::create_dir_all(&ai_dir);
        match ai_make_covers(ctx, "", title, &frame, frame_ok, use_ref, &[ratio.to_string()], &ai_dir, "jycover", &mut tmp_covers).await {
            Ok(_) => {
                if let Some(p) = tmp_covers.first() {
                    cover_jpg = Some(PathBuf::from(p));
                    ctx.log("INFO", "剪映版封面：AI 封面已生成");
                }
            }
            Err(e) => ctx.log("WARN", &format!("剪映版 AI 封面失败，回退首帧底图：{e}")),
        }
    }
    let cover = match cover_jpg {
        Some(p) if p.is_file() => p,
        _ => jy_cover_from_frame(&ctx.tools.ffmpeg, input, title, cw, ch, work).await?,
    };
    let _ = stem;
    jy_cover_to_video(&ctx.tools.ffmpeg, &cover, cw, ch, work).await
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
            font: "msyh".into(), size: 12, px_size: None, kw_font: String::new(), kw_size: 14,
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
