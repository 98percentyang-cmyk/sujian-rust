//! 二创去重 · 原版流程（严格对齐原版 `QuChongJianYing.cs` 的四步）
//!
//! 1. **片段归类**（原版 `RunAnalysisAsync`）：把逐条字幕合并成语义片段并标类型
//!    （narration 解说 / srt 对白），片段间隔 > 1.5s 时补一个 `hua` 画面段 ——
//!    片段表由此**连续覆盖整条视频**，画面不会在句间硬跳。
//! 2. **批量文案**（原版 `GenerateRewriteAsync` 非 disrupt 分支）：整篇脚本一次喂给模型，
//!    每段给 `min_quantity / max_quantity` 区间（不是"必须正好 N 字"），要求像一篇完整解说词；
//!    字数锚点：narration 段按原文长度 ×0.8~1.2，其余按「段时长 × 配音语速」×0.8~1.2。
//! 3. **字数审核**（原版 `AuditGaixieNarrationAsync`）：估算配音时长 `字数 / 语速`，
//!    与画面时长之比落在 [0.8, 1.2] 之外才重写。原版按 4 字/秒估算，我们的配音音色实测
//!    语速不同（云希 @1.0 ≈ 5.29 字/秒），这里换成实测语速 —— 否则会把合格文案判成超标、
//!    越审越短。
//! 4. 逐段配音（`DubOneItemAsync`）：每段独立合成 → 裁首尾静音 → 以真实时长进时间轴。
//!
//! 与早期「一句对一段、每句字数 = 配额 ±1」的做法相比：那种写法逼着模型每段只写一个短句，
//! 产出是标签式短语（"校花伸出长腿 / 搭在男人背上"），念出来像拼凑；原版是把整篇剧情交给
//! 模型写连贯旁白，再按段分配时长，所以听起来像一个人从头讲到尾。

use anyhow::Result;
use sj_media::Segment;

/// 原版 `RunAnalysisAsync`：相邻片段间隔超过这个秒数，补一个 `hua` 画面段（无台词画面）
pub const GAP_HUA: f64 = 1.5;

/// 本机实测：微软 Edge 配音「云希」语速 1.0 时约 4.51 字/秒（不含标点，已裁首尾静音）。
/// 标定来源：2026-12-25 实测 语速 1.25 → 16 段共 443 字 / 78.56s = 5.64 字/秒，÷1.25 得 4.51。
/// 原版 `AuditGaixieNarrationAsync` 用 4 字/秒做估算；我们的音色不同，必须按实测标定，
/// 否则审核口径和真实配音时长对不上（曾误标 5.29，导致审核把超长段判成合格、成片整体放慢 11%）。
pub const TTS_CPS_1X: f64 = 4.51;

/// 配音语速（字/秒）：随界面语速滑杆线性缩放
pub fn clip_cps(speed: f32) -> f64 {
    TTS_CPS_1X * (speed as f64).clamp(0.5, 2.0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipKind {
    /// 解说：要生成/改写文案并配音
    Narration,
    /// 对白：保留原片对话时播原声，不保留时转成解说
    Dialogue,
    /// 画面：无台词的留白（间隔 > 1.5s），原版在这段只播画面
    Picture,
}

impl ClipKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            ClipKind::Narration => "narration",
            ClipKind::Dialogue => "srt",
            ClipKind::Picture => "hua",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Clip {
    pub sta: f64,
    pub end: f64,
    pub kind: ClipKind,
    /// 原文（对白/解说台词或画面描述）
    pub orig: String,
    /// 最终解说词；空 = 这段不配音（保留原声或纯画面）
    pub text: String,
    /// 逐段配音文件（24k 单声道 wav）
    pub audio: Option<std::path::PathBuf>,
    /// 配音真实时长（裁静音后），秒
    pub audio_dur: f64,
}

impl Clip {
    pub fn dur(&self) -> f64 {
        (self.end - self.sta).max(0.05)
    }
    /// 是否需要配音
    pub fn dubbed(&self) -> bool {
        self.kind == ClipKind::Narration && !self.text.trim().is_empty()
    }
}

/// 会被念出来的字数（标点、空白不计），与配音语速标定口径一致
pub fn spoken_len(s: &str) -> usize {
    const PUNCT: &str = "、。，！？；：“”‘’（）《》…—·,.!?;:\"'()[]{}<>~～-";
    s.chars().filter(|c| !c.is_whitespace() && !PUNCT.contains(*c)).count()
}

/// 含标点的字符数（对齐原版 C# `string.Length` 口径）
pub fn full_len(s: &str) -> usize {
    s.chars().count()
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

// ---------------------------------------------------------------- 1. 片段归类

const CLS_SYSTEM: &str = "你是短视频解说稿的镜头分段助手。输入是一段视频的逐条字幕，每行格式为「序号: [开始秒-结束秒] 台词文本」。\n\
\n\
任务：把相邻的字幕行按语义合并成「片段」，并给每个片段标注类型：\n\
- narration：解说的口播叙述（第三人称讲述剧情、人物动作或事件）\n\
- srt：人物直接说出的对白/台词（第一人称对话）\n\
- hua：只有画面、没有说话内容、也没有解说可配的留白段落\n\
\n\
规则：\n\
1. 只能整行合并，禁止拆分或改写任何一条字幕；每个片段由连续若干行组成。\n\
2. 片段时长控制在 3~10 秒（一般 1~3 行），切点落在语义完整的地方：不要把一句完整的话拆进两个片段，也不要把两件不相干的事硬并成一段。\n\
3. 类型按内容判断：只有明显是人物直接开口说话时才标 srt；其余一律标 narration；字幕里有文字的不要标 hua。\n\
4. 输出必须覆盖全部序号（从 1 到最后一行），不重不漏、顺序递增。\n\
\n\
只输出 JSON 数组，不要任何解释或代码块标记，元素格式：{\"from\": 起始序号, \"to\": 结束序号, \"type\": \"narration\" 或 \"srt\"}";

fn parse_groups(raw: &str, n: usize) -> Option<Vec<(usize, usize, ClipKind)>> {
    let a = raw.find('[')?;
    let b = raw.rfind(']')?;
    if b <= a {
        return None;
    }
    let v: Vec<serde_json::Value> = serde_json::from_str(&raw[a..=b]).ok()?;
    let mut out: Vec<(usize, usize, ClipKind)> = Vec::new();
    let mut expect = 0usize; // 下一条待覆盖的 0 基行号
    for it in v {
        let from = it.get("from")?.as_u64()? as usize;
        let to = it.get("to")?.as_u64()? as usize;
        if from != expect + 1 || to < from || to > n {
            return None;
        }
        let ty = it.get("type").and_then(|x| x.as_str()).unwrap_or("narration").to_ascii_lowercase();
        // 字幕里带文字的行不做 hua（hua 只由间隔补段生成），避免整段丢声
        let kind = if ty.contains("srt") || ty.contains("对白") || ty.contains("对话") {
            ClipKind::Dialogue
        } else {
            ClipKind::Narration
        };
        out.push((from - 1, to - 1, kind));
        expect = to;
    }
    if expect != n {
        return None;
    }
    Some(out)
}

/// 回退分组：按 4 秒左右贪心合并（保证片段不被拆坏，也不至于长到一句错就整片错位）
pub fn greedy_groups(asr: &[Segment]) -> Vec<(usize, usize, ClipKind)> {
    let mut out = Vec::new();
    if asr.is_empty() {
        return out;
    }
    let mut a = 0usize;
    let mut i = 1usize;
    while i <= asr.len() {
        let at_end = i == asr.len();
        let dur = asr[i - 1].end - asr[a].start;
        let gap = if at_end { 0.0 } else { asr[i].start - asr[i - 1].end };
        let next_dur = if at_end { 0.0 } else { asr[i].end - asr[i].start };
        if at_end || dur >= 4.0 || gap > 0.6 || dur + next_dur > 8.0 {
            out.push((a, i - 1, ClipKind::Narration));
            a = i;
        }
        i += 1;
    }
    out
}

/// 片段归类：AI 合并（失败退回贪心合并）+ 间隔 > 1.5s 补 `hua` 画面段。
/// 返回 (片段表, 摘要日志, 是否 AI 成功)。
pub async fn classify_clips(
    cfg: &sj_core::Config,
    model: &str,
    asr: &[Segment],
) -> (Vec<Clip>, String, bool) {
    if asr.is_empty() {
        return (Vec::new(), "无字幕段，跳过片段归类".into(), true);
    }
    let mut user = String::new();
    for (i, s) in asr.iter().enumerate() {
        user.push_str(&format!("{}: [{:.2}-{:.2}] {}\n", i + 1, s.start, s.end, s.text.trim()));
    }
    let opts = sj_ai::ChatOpts {
        base: cfg.llm_base.clone(),
        key: cfg.llm_key.clone(),
        model: if model.trim().is_empty() { cfg.llm_model.clone() } else { model.to_string() },
        system: CLS_SYSTEM.to_string(),
        user: format!("字幕如下：\n{user}"),
        temperature: 0.2,
    };
    let mut ai_err = String::new();
    let groups = match sj_ai::chat(&opts).await {
        Ok(raw) => match parse_groups(&raw, asr.len()) {
            Some(g) => Some(g),
            None => {
                ai_err = format!("AI 分组结果未通过校验（{}）", raw.chars().take(120).collect::<String>());
                None
            }
        },
        Err(e) => {
            ai_err = format!("{e:#}");
            None
        }
    };
    let (groups, ai_ok) = match groups {
        Some(g) => (g, true),
        None => (greedy_groups(asr), false),
    };

    let mut base: Vec<Clip> = Vec::with_capacity(groups.len());
    for (a, b, kind) in &groups {
        let sta = asr[*a].start;
        let end = asr[*b].end;
        let orig = asr[*a..=*b]
            .iter()
            .map(|s| s.text.trim().to_string())
            .collect::<Vec<_>>()
            .join("");
        base.push(Clip {
            sta: round2(sta),
            end: round2(end),
            kind: *kind,
            orig,
            text: String::new(),
            audio: None,
            audio_dur: 0.0,
        });
    }

    // 间隔 > GAP_HUA 补画面段（原版 RunAnalysisAsync 第 850-865 行）
    let mut clips: Vec<Clip> = Vec::with_capacity(base.len() + 4);
    let mut hua = 0usize;
    for (i, c) in base.iter().enumerate() {
        clips.push(c.clone());
        if let Some(n) = base.get(i + 1) {
            if n.sta - c.end > GAP_HUA {
                clips.push(Clip {
                    sta: round2(c.end),
                    end: round2(n.sta),
                    kind: ClipKind::Picture,
                    orig: String::new(),
                    text: String::new(),
                    audio: None,
                    audio_dur: 0.0,
                });
                hua += 1;
            }
        }
    }
    // 原版「二创去重·剪映版」的分段来自 Whisper 逐句区间，**首尾天然相接**（本段 end = 下一段 sta），
    // 所以逐段取源区间时画面是连续的一条，只靠 0.8~1.2 变速消化空口。
    // 我们这边的分段来自逐行 ASR，行与行之间有 0.06~1.5s 的短气口；不补齐就会在每条接缝处
    // 产生一次源画面跳切（实测 16 个接缝里 11 个有断口）。这里按原版口径把短气口并进前一段，
    // 让源区间重新首尾相接；> GAP_HUA 的空档已由上面的画面段（hua）填满，同样是连续的。
    for i in 0..clips.len().saturating_sub(1) {
        let next_sta = clips[i + 1].sta;
        if next_sta > clips[i].end + 0.0005 {
            clips[i].end = round2(next_sta);
        }
    }

    let narr = clips.iter().filter(|c| c.kind == ClipKind::Narration).count();
    let dlg = clips.iter().filter(|c| c.kind == ClipKind::Dialogue).count();
    let avg = clips.iter().map(|c| c.dur()).sum::<f64>() / clips.len() as f64;
    let mut note = format!(
        "{} 行字幕 → {} 段（{}：解说 {} / 对白 {}），补画面段（间隔>{:.1}s）{} 个，平均段长 {:.2}s",
        asr.len(),
        clips.len(),
        if ai_ok { "AI 合并" } else { "贪心合并回退" },
        narr,
        dlg,
        GAP_HUA,
        hua,
        avg
    );
    if !ai_err.is_empty() {
        note.push_str(&format!("；AI 未生效原因：{ai_err}"));
    }
    (clips, note, ai_ok)
}

// ---------------------------------------------------------------- 2. 批量文案

/// 原版 `GenerateRewriteAsync` 的批量改写提示词（`{language}` / `{keep_original_instruction}` 占位）
// 原版批量改写提示词 `GaixieBatchWenAn2` 原文见 `crate::prompts::GAIXIE_BATCH_WENAN2`（与原版服务端下发逐字一致）

const KEEP_ORIGINAL_INSTR: &str = "本次任务是「保留原片，只改写解说」：\n- 输入数组包含整个视频脚本的所有片段（type：narration解说、srt原片对话、hua画面描述），按时间顺序排列，供你完整理解视频剧情和上下文。\n- 你只需要改写 need_narration=true 的片段，核心事实、动作顺序、因果关系绝不能变，人物称呼保持不变、用词风格不变，就是修改语句内容和用词。\n- 信息完整度是最高要求：原文中的每一个信息点（人物、动作、对象、结果、细节）都必须在新文案中完整保留，不得省略、不得概括。但这是同义改写，不是扩写——改写后字数应与原文字数大致相当，禁止添加原文没有的修饰词，禁止堆砌同义词把句子拉长。\n- 表达要自然口语化：像真人解说一样说话，避免生硬的书面压缩句式。\n- 字数必须严格落在该片段 min_quantity 到 max_quantity 之间（超出上限和低于下限都算不合格），与原文信息量对等，禁止大幅超出 max_quantity。\n- need_narration=false 的片段（srt原片对话和 hua画面描述）仅作为上下文参考，帮助你理解剧情和保证衔接，它们的原文会原样保留，你不需要改写它们，也绝对不要输出它们。\n- 改写解说时，必须结合前后文（包括相邻的 srt 对话和 hua 画面），让新解说与原片台词、画面在叙事上自然衔接，避免出现解说讲A、紧接着原片讲B却毫无关联的割裂感。\n- 输出时，只输出 need_narration=true 片段的 id 和 text，不要输出其他片段。";

const FULL_NARRATION_INSTR: &str = "本次任务是「将原片全部转化为解说」：\n- 输入数组包含整个视频脚本的所有片段（type：narration解说、srt原片对话、hua画面描述）。\n- 请将所有片段统一转化为解说文案，形成一篇完整连贯的解说词：\n  - narration：对原文案进行同义改写，核心事实、动作顺序、因果关系绝不能变，人物称呼保持不变、用词风格不变，就是修改语句内容和用词，改写后字数与原文字数大致相当。\n  - srt（对话转解说）：根据对话内容结合前后文，将对话转化为第三人称叙事视角。\n  - hua（画面转解说）：根据画面视觉内容结合前后文，以第三人称视角描述场景和事件。\n- 每个片段的新解说词字数必须严格落在该片段 min_quantity 到 max_quantity 之间（超出上限和低于下限都算不合格）。\n- 输出时，输出所有片段的 id 和 text。";

/// 该片段是否需要生成解说词（原版：`needRewrite = !keepOriginal || type == "narration"`）
pub fn need_narration(c: &Clip, keep_original: bool) -> bool {
    match c.kind {
        ClipKind::Narration => true,
        ClipKind::Dialogue => !keep_original,
        // 画面段没有画面描述（未接视觉模型）时不硬写，保持纯画面
        ClipKind::Picture => false,
    }
}

/// 字数区间（原版 `GenerateRewriteAsync` 第 1669-1685 行）：
///   * narration 且原文非空 → 原文长度 ×0.8 ~ ×1.2
///   * 其余 → 段时长 × 语速 ×0.8 ~ ×1.2，下限 10 字
pub fn quota_range(c: &Clip, keep_original: bool, cps: f64) -> (usize, usize) {
    if c.kind == ClipKind::Narration && full_len(c.orig.trim()) > 0 {
        let ol = full_len(c.orig.trim()) as f64;
        let min = (ol * 0.8).round().max(1.0) as usize;
        let max = (ol * 1.2).round().max(min as f64) as usize;
        (min, max)
    } else if need_narration(c, keep_original) {
        let dur = c.dur();
        let min = (dur * cps * 0.8).round().max(10.0) as usize;
        let max = (dur * cps * 1.2).round().max(min as f64) as usize;
        (min, max)
    } else {
        (0, 0)
    }
}

struct SegJson {
    id: usize,
    text: String,
}

fn parse_id_text(raw: &str) -> Option<Vec<SegJson>> {
    let a = raw.find('[')?;
    let b = raw.rfind(']')?;
    if b <= a {
        return None;
    }
    let v: Vec<serde_json::Value> = serde_json::from_str(&raw[a..=b]).ok()?;
    let out: Vec<SegJson> = v
        .iter()
        .filter_map(|it| {
            let id = it.get("id")?.as_u64()? as usize;
            let text = it.get("text")?.as_str()?.trim().to_string();
            if text.is_empty() {
                None
            } else {
                Some(SegJson { id, text })
            }
        })
        .collect();
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

pub struct RewriteNote {
    pub note: String,
    pub script: String,
    pub ai_ok: bool,
}

/// 原版 `KeepOpeningCheckBox`：`for (i=0; i<segs.Count && !(segs[i].sta >= 5.0); i++) cutoff = i+1;`
/// —— 开头 5 秒内（段起点 < 5s）的片段不参与改写（只改写后面的内容）。
pub fn keep_opening_cutoff(clips: &[Clip]) -> usize {
    let mut cutoff = 0usize;
    for (i, c) in clips.iter().enumerate() {
        if c.sta >= 5.0 {
            break;
        }
        cutoff = i + 1;
    }
    cutoff
}

/// 整篇批量改写（原版 `GenerateRewriteAsync` 非 disrupt 分支，提示词 `GaixieBatchWenAn2` 原文）。
/// 会把 `clips` 的 `text` / `kind` 更新到最终状态。
pub async fn rewrite_clips(
    cfg: &sj_core::Config,
    model: &str,
    clips: &mut [Clip],
    lang: &str,
    keep_original: bool,
    cps: f64,
    keep_opening: bool,
) -> Result<RewriteNote> {
    let lang_name = match lang {
        "en" => "English",
        "ja" => "日本語",
        _ => "中文",
    };
    // 原版 `keepOpeningCutoff`：开头 5 秒内的片段 needRewrite=false（原文不动）
    let cutoff = if keep_opening { keep_opening_cutoff(clips) } else { 0 };
    let mut input = Vec::with_capacity(clips.len());
    let mut need_cnt = 0usize;
    for (i, c) in clips.iter().enumerate() {
        let need = i >= cutoff && need_narration(c, keep_original);
        if need {
            need_cnt += 1;
        }
        let (min_q, max_q) = if need { quota_range(c, keep_original, cps) } else { (0, 0) };
        input.push(serde_json::json!({
            "id": i + 1,
            "type": c.kind.as_str(),
            "content": c.orig.trim(),
            "need_narration": need,
            "min_quantity": min_q,
            "max_quantity": max_q,
        }));
    }
    if need_cnt == 0 {
        return Ok(RewriteNote {
            note: "无需要解说的片段".into(),
            script: String::new(),
            ai_ok: false,
        });
    }
    let instr = if keep_original { KEEP_ORIGINAL_INSTR } else { FULL_NARRATION_INSTR };
    let system = crate::prompts::GAIXIE_BATCH_WENAN2
        .replace("{language}", lang_name)
        .replace("{keep_original_instruction}", instr);
    let user = serde_json::Value::Array(input).to_string();
    let opts = sj_ai::ChatOpts {
        base: cfg.llm_base.clone(),
        key: cfg.llm_key.clone(),
        model: if model.trim().is_empty() { cfg.llm_model.clone() } else { model.to_string() },
        system,
        user,
        temperature: 0.5,
    };
    let raw = sj_ai::chat(&opts).await?;
    let got = parse_id_text(&raw).ok_or_else(|| {
        anyhow::anyhow!("批量文案不是合法 JSON 数组：{}", raw.chars().take(200).collect::<String>())
    })?;
    let mut texts: Vec<Option<String>> = vec![None; clips.len()];
    for g in got {
        if g.id >= 1 && g.id <= clips.len() {
            texts[g.id - 1] = Some(g.text);
        }
    }
    let mut missing = 0usize;
    let mut before = 0usize;
    let mut after = 0usize;
    for (i, c) in clips.iter_mut().enumerate() {
        let need = i >= cutoff && need_narration(c, keep_original);
        if need {
            before += spoken_len(&c.orig);
            match texts[i].take() {
                Some(t) => {
                    after += spoken_len(&t);
                    // 原版：needRewrite 的片段 new_type 一律变 narration（对白转解说）
                    c.kind = ClipKind::Narration;
                    c.text = t;
                }
                None => {
                    // 原版：模型漏掉的片段 newContent = 原 content（不丢声）
                    missing += 1;
                    let o = c.orig.trim().to_string();
                    after += spoken_len(&o);
                    c.kind = ClipKind::Narration;
                    c.text = o;
                }
            }
        }
    }
    let script: String = clips.iter().filter(|c| c.dubbed()).map(|c| c.text.trim().to_string()).collect::<Vec<_>>().join("");
    let mut note = format!(
        "{}：{} 段 → 改写 {} 段（{} 字 → {} 字，语速标定 {:.2} 字/秒）",
        if keep_original { "保留原片对话·只改写解说" } else { "全文解说·不保留原片对话" },
        clips.len(),
        need_cnt,
        before,
        after,
        cps
    );
    if missing > 0 {
        note.push_str(&format!("；模型漏回 {missing} 段，已沿用原文"));
    }
    Ok(RewriteNote { note, script, ai_ok: true })
}

// ---------------------------------------------------------------- 3. 字数审核

/// 字数审核（原版 `AuditGaixieNarrationAsync`，提示词 `ShenheTextLength` 原文见
/// `crate::prompts::SHENHE_TEXT_LENGTH`）：估算配音时长与画面时长之比不在 [0.8,1.2]
/// 的片段才送去重写。返回摘要日志。
pub async fn audit_clips(
    cfg: &sj_core::Config,
    model: &str,
    clips: &mut [Clip],
    cps: f64,
    lang: &str,
) -> String {
    let lang_name = match lang {
        "en" => "English",
        "ja" => "日本語",
        _ => "中文",
    };
    let mut to_fix: Vec<serde_json::Value> = Vec::new();
    let mut total = 0usize;
    let (mut lo_n, mut hi_n) = (0usize, 0usize);
    for (i, c) in clips.iter().enumerate() {
        if !c.dubbed() {
            continue;
        }
        total += 1;
        let dur = c.dur();
        let est = spoken_len(&c.text) as f64 / cps;
        let ratio = est / dur;
        if ratio < 0.8 {
            lo_n += 1;
        } else if ratio > 1.2 {
            hi_n += 1;
        }
        if ratio < 0.8 || ratio > 1.2 {
            let min_q = (dur * cps * 0.8).round().max(1.0) as usize;
            let max_q = (dur * cps * 1.2).round().max(min_q as f64) as usize;
            to_fix.push(serde_json::json!({
                "id": i + 1,
                "current_text": c.text,
                "min_quantity": min_q,
                "max_quantity": max_q,
                "duration": round2(dur),
            }));
        }
    }
    if to_fix.is_empty() {
        return format!("字数审核：{total} 段配音时长估算全部落在 0.8~1.2 区间，无需重写");
    }
    let full_script: Vec<serde_json::Value> = clips
        .iter()
        .enumerate()
        .map(|(i, c)| {
            serde_json::json!({
                "id": i + 1,
                "type": c.kind.as_str(),
                "text": if c.text.trim().is_empty() { c.orig.trim() } else { c.text.trim() },
                "duration": round2(c.dur()),
            })
        })
        .collect();
    let user = format!(
        "【完整脚本（JSON）】\n{}\n\n【待重写片段列表（JSON）】\n{}\n\n【解说语言】\n{}",
        serde_json::Value::Array(full_script),
        serde_json::Value::Array(to_fix.clone()),
        lang_name
    );
    let opts = sj_ai::ChatOpts {
        base: cfg.llm_base.clone(),
        key: cfg.llm_key.clone(),
        model: if model.trim().is_empty() { cfg.llm_model.clone() } else { model.to_string() },
        system: crate::prompts::SHENHE_TEXT_LENGTH.to_string(),
        user,
        temperature: 0.4,
    };
    let mut applied = 0usize;
    let mut why = String::new();
    match sj_ai::chat(&opts).await {
        Ok(raw) => match parse_id_text(&raw) {
            Some(got) => {
                for g in got {
                    if g.id >= 1 && g.id <= clips.len() {
                        let c = &mut clips[g.id - 1];
                        if c.dubbed() {
                            c.text = g.text;
                            applied += 1;
                        }
                    }
                }
                if applied == 0 {
                    why = "模型返回的 id 均不在待重写列表".into();
                }
            }
            None => why = format!("模型返回无法解析为 JSON 数组：{}", raw.chars().take(120).collect::<String>()),
        },
        Err(e) => why = format!("审核调用失败：{e:#}"),
    }
    let mut note = format!(
        "字数审核：{total} 段里 {lo_n} 段偏短(<0.8)、{hi_n} 段偏长(>1.2)，送重写 {} 段，采纳 {applied} 段",
        to_fix.len()
    );
    if !why.is_empty() && applied == 0 {
        note.push_str(&format!("（未生效：{why}）"));
    }
    note
}

// ---------------------------------------------------------------- 3b. 批量直出（原版 PiliangZhiChu.cs）

/// 原版 `PiliangZhiChu.ComputeQuantity`：字数区间（`cps` 用我们标定的配音语速，原版 `_realSpeed` 同义）
///   * narration 且原文非空：max = min(原文长度×1.2, 段时长×语速)，min = max(4, max×0.8)
///   * narration 原文为空 / srt：min = max(4, dur×cps×0.8)，max = max(min, dur×cps)
///   * hua：min = 0，max = dur×cps
pub fn quota_range_zhichu(c: &Clip, cps: f64) -> (usize, usize) {
    let dur = c.end - c.sta;
    match c.kind {
        ClipKind::Narration => {
            // 原版 `seg.content.Length`：原文长度按字符计数（含标点），不按有效字数
            let len = c.orig.trim().chars().count();
            if len > 0 {
                let cap = (dur * cps).round().max(1.0) as usize;
                let len12 = (len as f64 * 1.2).round().max(1.0) as usize;
                let max_q = len12.min(cap);
                let min_q = ((max_q as f64 * 0.8).round() as usize).max(4);
                (min_q, max_q)
            } else {
                let min_q = ((dur * cps * 0.8).round() as usize).max(4);
                let max_q = ((dur * cps).round() as usize).max(min_q);
                (min_q, max_q)
            }
        }
        ClipKind::Dialogue => {
            let min_q = ((dur * cps * 0.8).round() as usize).max(4);
            let max_q = ((dur * cps).round() as usize).max(min_q);
            (min_q, max_q)
        }
        ClipKind::Picture => (0, (dur * cps).round().max(0.0) as usize),
    }
}

/// 批量直出改写（原版 `PiliangZhiChu.GenerateRewriteAsync`，提示词 `ZhiChuGaiXieWenAn`）：
///   * `deep = false` → 「简单修改」同义替换；`deep = true` → 「深度修改」重组句式；
///   * 「保留原片对话 / 全文改写」两套规则取原版 `KeepOriginalInstruction` / `FullRewriteInstruction` 原文；
///   * 每段带 `need_narration / min_quantity / max_quantity`（`ComputeQuantity`）。
/// 会把 `clips` 的 `text` / `kind` 更新到最终状态（与剪映版 `rewrite_clips` 同一套落结果规则）。
pub async fn rewrite_clips_zhichu(
    cfg: &sj_core::Config,
    model: &str,
    clips: &mut [Clip],
    lang: &str,
    keep_original: bool,
    cps: f64,
    deep: bool,
) -> Result<RewriteNote> {
    let lang_name = match lang {
        "en" => "English",
        "ja" => "日本語",
        _ => "中文",
    };
    let mut input = Vec::with_capacity(clips.len());
    let mut need_cnt = 0usize;
    for (i, c) in clips.iter().enumerate() {
        let need = need_narration(c, keep_original);
        if need {
            need_cnt += 1;
        }
        let (min_q, max_q) = if need { quota_range_zhichu(c, cps) } else { (0, 0) };
        input.push(serde_json::json!({
            "id": i + 1,
            "type": c.kind.as_str(),
            "content": c.orig.trim(),
            "need_narration": need,
            "min_quantity": min_q,
            "max_quantity": max_q,
        }));
    }
    if need_cnt == 0 {
        return Ok(RewriteNote { note: "无需要解说的片段".into(), script: String::new(), ai_ok: false });
    }
    let mode_instr = if deep { crate::prompts::REWRITE_MODE_DEEP } else { crate::prompts::REWRITE_MODE_SIMPLE };
    let keep_instr = if keep_original { crate::prompts::ZHICHU_KEEP_ORIGINAL_INSTR } else { crate::prompts::ZHICHU_FULL_REWRITE_INSTR };
    let system = crate::prompts::ZHICHU_GAIXIE_WENAN
        .replace("{language}", lang_name)
        .replace("{rewrite_mode_instruction}", mode_instr)
        .replace("{keep_original_instruction}", keep_instr);
    let user = serde_json::Value::Array(input).to_string();
    let opts = sj_ai::ChatOpts {
        base: cfg.llm_base.clone(),
        key: cfg.llm_key.clone(),
        model: if model.trim().is_empty() { cfg.llm_model.clone() } else { model.to_string() },
        system,
        user,
        temperature: 0.5,
    };
    let raw = sj_ai::chat(&opts).await?;
    let got = parse_id_text(&raw).ok_or_else(|| {
        anyhow::anyhow!("批量直出文案不是合法 JSON 数组：{}", raw.chars().take(200).collect::<String>())
    })?;
    let mut texts: Vec<Option<String>> = vec![None; clips.len()];
    for g in got {
        if g.id >= 1 && g.id <= clips.len() {
            texts[g.id - 1] = Some(g.text);
        }
    }
    let mut missing = 0usize;
    let mut before = 0usize;
    let mut after = 0usize;
    for (i, c) in clips.iter_mut().enumerate() {
        if need_narration(c, keep_original) {
            before += spoken_len(&c.orig);
            match texts[i].take() {
                Some(t) => {
                    after += spoken_len(&t);
                    c.kind = ClipKind::Narration;
                    c.text = t;
                }
                None => {
                    missing += 1;
                    let o = c.orig.trim().to_string();
                    after += spoken_len(&o);
                    c.kind = ClipKind::Narration;
                    c.text = o;
                }
            }
        }
    }
    let script: String = clips.iter().filter(|c| c.dubbed()).map(|c| c.text.trim().to_string()).collect::<Vec<_>>().join("");
    let mut note = format!(
        "批量直出·{}·{}：{} 段 → 改写 {} 段（{} 字 → {} 字，语速标定 {:.2} 字/秒）",
        if deep { "深度修改" } else { "简单修改" },
        if keep_original { "保留原片对话·只改写解说" } else { "全文解说·不保留原片对话" },
        clips.len(),
        need_cnt,
        before,
        after,
        cps
    );
    if missing > 0 {
        note.push_str(&format!("；模型漏回 {missing} 段，已沿用原文"));
    }
    Ok(RewriteNote { note, script, ai_ok: true })
}

// ---------------------------------------------------------------- 3c. 直出单页·扰动改写（原版 QuChongZhiChu.cs disrupt 分支）

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

/// 原版直出页「改写模式 / 改写方式 / 保留原片比例 / 目标时长 / 自定义改写提示词 / 保留开头」
#[derive(Debug, Clone)]
pub struct DisruptOpts<'a> {
    /// 改写方式：true = 主线剧情（DisruptMainLine），false = 深度改写（DisruptDeep）
    pub main_line: bool,
    /// 保留原片比例下拉索引（0..=10 → 0%..100%）
    pub ratio_index: i32,
    /// 目标时长百分比（滑块 50 表示原片总长的 50%）
    pub duration_percent: f64,
    /// 自定义改写要求（非空时代替默认的 主线/深度 提示词）
    pub custom_prompt: &'a str,
    pub keep_opening: bool,
    pub lang: &'a str,
}

#[derive(Debug, Clone, serde::Deserialize)]
struct DisruptItem {
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    sta: f64,
    #[serde(default)]
    end: f64,
}

fn parse_disrupt(raw: &str) -> Option<Vec<DisruptItem>> {
    let a = raw.find('[')?;
    let b = raw.rfind(']')?;
    if b <= a {
        return None;
    }
    let mut v: Vec<DisruptItem> = serde_json::from_str(&raw[a..=b]).ok()?;
    v.sort_by(|x, y| x.sta.total_cmp(&y.sta));
    Some(v)
}

/// 原版 `FindOriginalSegment`：按 sta/end 精确匹配 → 区间包含 → sta 落在区间内
fn find_original_clip<'a>(clips: &'a [Clip], sta: f64, end: f64) -> Option<&'a Clip> {
    clips
        .iter()
        .find(|s| (s.sta - sta).abs() < 0.05 && (s.end - end).abs() < 0.05)
        .or_else(|| clips.iter().find(|s| sta >= s.sta - 0.05 && end <= s.end + 0.05))
        .or_else(|| clips.iter().find(|s| sta >= s.sta && sta < s.end))
}

/// 原版 `MapSegmentType`：srt/对话 → srt，hua/画面 → hua，其它 → narration
fn map_segment_kind(t: &str) -> ClipKind {
    match t.trim() {
        "srt" | "对话" => ClipKind::Dialogue,
        "hua" | "画面" => ClipKind::Picture,
        _ => ClipKind::Narration,
    }
}

/// 把模型返回的 `[{type,text,sta,end}]` 落成新的片段表（纯函数，便于单测）
fn apply_disrupt_items(clips: &[Clip], items: &[DisruptItem]) -> Vec<Clip> {
    let mut out = Vec::new();
    for r in items {
        if r.text.trim().is_empty() {
            continue;
        }
        let orig = find_original_clip(clips, r.sta, r.end);
        let (orig_text, kind) = match orig {
            Some(s) => (s.orig.clone(), map_segment_kind(&r.kind)),
            None => (String::new(), map_segment_kind(&r.kind)),
        };
        // 原版：只有 narration 才配音（text = 新文案）；srt/hua 走原片画面/原声，不配音
        let text = match kind {
            ClipKind::Narration => r.text.trim().to_string(),
            _ => String::new(),
        };
        out.push(Clip {
            sta: r.sta,
            end: if r.end > r.sta + 0.05 { r.end } else { r.sta + 0.05 },
            kind,
            orig: orig_text,
            text,
            audio: None,
            audio_dur: 0.0,
        });
    }
    out
}

/// 直出单页·扰动改写（原版 `QuChongZhiChu.GenerateRewriteAsync` 的 `disrupt` 分支）：
/// 提示词 = `GaixieSendWen1` 原文 + 【改写方式】+【保留原片比例】+【目标时长（秒）】+【输出语言】
/// (+【额外要求】保留开头) + 原片脚本 JSON；模型返回一套新的 `[{type,text,sta,end}]` 脚本，
/// sta/end 直接复制自原片片段（不重叠、按 sta 升序）。返回新的片段表（替换原片段表后照常配音）。
pub async fn rewrite_disrupt(
    cfg: &sj_core::Config,
    model: &str,
    clips: &[Clip],
    opts: &DisruptOpts<'_>,
) -> Result<Vec<Clip>> {
    if clips.is_empty() {
        anyhow::bail!("原片脚本为空，无法扰动改写");
    }
    let lang_name = match opts.lang {
        "en" => "English",
        "ja" => "日本語",
        _ => "中文",
    };
    let mut rewrite_requirement = opts.custom_prompt.trim().to_string();
    if rewrite_requirement.is_empty() {
        rewrite_requirement = if opts.main_line {
            crate::prompts::DISRUPT_MAIN_LINE.trim().to_string()
        } else {
            crate::prompts::DISRUPT_DEEP.trim().to_string()
        };
    }
    let ratio = format!("{}%", opts.ratio_index.clamp(0, 10) * 10);
    let max_end = clips.iter().map(|c| c.end).fold(f64::MIN, f64::max);
    let min_sta = clips.iter().map(|c| c.sta).fold(f64::MAX, f64::min);
    let orig_dur = max_end - min_sta;
    let percent = opts.duration_percent / 100.0;
    let mut target = round1(orig_dur * percent);
    if target <= 0.0 {
        target = round1(orig_dur / 2.0);
    }
    if target >= orig_dur {
        target = round1(orig_dur - 0.1);
    }
    let script: Vec<serde_json::Value> = clips
        .iter()
        .enumerate()
        .map(|(i, c)| {
            serde_json::json!({
                "id": i + 1,
                "type": c.kind.as_str(),
                "text": c.orig.trim(),
                "sta": round2(c.sta),
                "end": round2(c.end),
            })
        })
        .collect();
    let keep_opening_instr = if opts.keep_opening {
        "\n\n【额外要求】必须保留原视频开头部分的文案内容，后面的内容再按改写方式改写。"
    } else {
        ""
    };
    let system = format!(
        "{}\n\n【改写方式】\n{}\n\n【保留原片比例】\n{}\n\n【目标时长（秒）】\n{}\n\n【输出语言】\n{}{}",
        crate::prompts::GAIXIE_SEND_WEN1.trim_end(),
        rewrite_requirement,
        ratio,
        target,
        lang_name,
        keep_opening_instr
    );
    let user = serde_json::Value::Array(script).to_string();
    let copts = sj_ai::ChatOpts {
        base: cfg.llm_base.clone(),
        key: cfg.llm_key.clone(),
        model: if model.trim().is_empty() { cfg.llm_model.clone() } else { model.to_string() },
        system,
        user,
        temperature: 0.6,
    };
    let raw = sj_ai::chat(&copts).await?;
    let items = parse_disrupt(&raw).ok_or_else(|| {
        anyhow::anyhow!("扰动改写结果不是合法 JSON 数组：{}", raw.chars().take(200).collect::<String>())
    })?;
    let out = apply_disrupt_items(clips, &items);
    if out.is_empty() {
        anyhow::bail!("AI生成失败：所有文案内容均为空，请重试。");
    }
    Ok(out)
}

/// 原版 `ExportJianYing.PunctRegex`：`[，。！？；：、"''【】《》（）…—,\.!\?;:]+`
fn is_punct(c: char) -> bool {
    matches!(
        c,
        '，' | '。' | '！' | '？' | '；' | '：' | '、' | '"' | '\'' | '【' | '】' | '《' | '》' | '（' | '）' | '…' | '—'
            | ',' | '.' | '!' | '?' | ';' | ':'
    )
}

/// 字幕分块（对齐原版 `ExportJianYing.SplitTextByPunctuation(text, keepPunctuation=false, maxChars)`）：
///   1. **每遇到一个标点就切一刀**（短语气词也单独成块，原版就是这么切的）；
///   2. 去掉全部标点（原版字幕不带标点）；
///   3. 单块超过 max_chars 时再按 max_chars 硬切（AddSplit）；
/// 时间仍按字符数占比分配到该片段时长上（对齐原版 `BuildDraftContent` 的等比切分）。
pub fn subtitle_segments(text: &str, start: f64, dur: f64, max_chars: usize) -> Vec<Segment> {
    let maxc = max_chars.max(4);
    let mut clauses: Vec<String> = Vec::new();
    let mut cur = String::new();
    for ch in text.chars() {
        if is_punct(ch) {
            let t = cur.trim().to_string();
            if !t.is_empty() {
                clauses.push(t);
            }
            cur.clear();
        } else {
            cur.push(ch);
        }
    }
    let t = cur.trim().to_string();
    if !t.is_empty() {
        clauses.push(t);
    }
    // AddSplit：超过 maxChars 的块按 maxChars 硬切
    let mut chunks: Vec<String> = Vec::new();
    for c in clauses {
        let chars: Vec<char> = c.chars().collect();
        if chars.len() <= maxc {
            chunks.push(c);
        } else {
            for part in chars.chunks(maxc) {
                let s: String = part.iter().collect();
                if !s.trim().is_empty() {
                    chunks.push(s);
                }
            }
        }
    }
    if chunks.is_empty() {
        return Vec::new();
    }
    let total: usize = chunks.iter().map(|c| full_len(c).max(1)).sum();
    let mut out = Vec::with_capacity(chunks.len());
    let mut cur_t = start;
    for (i, c) in chunks.iter().enumerate() {
        let frac = full_len(c).max(1) as f64 / total as f64;
        let d = if i + 1 == chunks.len() { start + dur - cur_t } else { dur * frac };
        let d = d.max(0.05);
        let end = if i + 1 == chunks.len() { start + dur } else { cur_t + d };
        out.push(Segment { start: cur_t, end, text: c.clone() });
        cur_t = end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(a: f64, b: f64, t: &str) -> Segment {
        Segment { start: a, end: b, text: t.to_string() }
    }

    #[test]
    fn parse_groups_requires_full_cover() {
        let ok = r#"[{"from":1,"to":2,"type":"narration"},{"from":3,"to":3,"type":"srt"}]"#;
        let g = parse_groups(ok, 3).expect("应通过校验");
        assert_eq!(g.len(), 2);
        assert_eq!(g[1], (2, 2, ClipKind::Dialogue));
        // 缺最后一行 → 校验失败（宁可回退也不能丢片段）
        let bad = r#"[{"from":1,"to":2,"type":"narration"}]"#;
        assert!(parse_groups(bad, 3).is_none());
        // 中间断开 → 失败
        let bad2 = r#"[{"from":1,"to":1,"type":"narration"},{"from":3,"to":3,"type":"narration"}]"#;
        assert!(parse_groups(bad2, 3).is_none());
    }

    #[test]
    fn greedy_groups_cover_all_lines_in_order() {
        let asr: Vec<Segment> = (0..10)
            .map(|i| seg(i as f64 * 1.8, i as f64 * 1.8 + 1.5, "字幕"))
            .collect();
        let g = greedy_groups(&asr);
        assert_eq!(g.first().unwrap().0, 0);
        assert_eq!(g.last().unwrap().1, 9);
        for w in g.windows(2) {
            assert_eq!(w[1].0, w[0].1 + 1, "分组必须首尾相接、不重不漏");
        }
        // 每段 3~5 秒（约 2~3 行）
        for (a, b, _) in &g {
            let d = asr[*b].end - asr[*a].start;
            assert!(d >= 1.5 && d <= 8.5, "段长异常 {d}");
        }
    }

    #[test]
    fn quota_matches_original_rule() {
        let c = Clip {
            sta: 0.0,
            end: 4.0,
            kind: ClipKind::Narration,
            orig: "一二三四五六七八九十".into(),
            text: String::new(),
            audio: None,
            audio_dur: 0.0,
        };
        // narration 段按原文长度 0.8~1.2
        assert_eq!(quota_range(&c, true, 6.0), (8, 12));
        // 对白段（改写成解说）按 时长×语速 0.8~1.2
        let d = Clip { kind: ClipKind::Dialogue, orig: "好".into(), ..c.clone() };
        assert_eq!(quota_range(&d, false, 6.0), (19, 29));
    }

    #[test]
    fn subtitle_chunks_cover_item_duration() {
        let segs = subtitle_segments("校花伸出大长腿，直接搭在男人的后背上，男人哪受过这般屈辱。", 10.0, 6.0, 12);
        assert!(segs.len() >= 2);
        assert!((segs.first().unwrap().start - 10.0).abs() < 1e-6);
        assert!((segs.last().unwrap().end - 16.0).abs() < 1e-6);
        for w in segs.windows(2) {
            assert!((w[1].start - w[0].end).abs() < 1e-6, "字幕块必须首尾相接");
        }
        for s in &segs {
            assert!(full_len(&s.text) <= 12);
        }
    }

    #[test]
    fn zhichu_quota_matches_original_compute_quantity() {
        // narration 有原文：max = min(len*1.2, dur*cps)，min = max(4, max*0.8)
        let c = Clip { sta: 0.0, end: 4.0, kind: ClipKind::Narration, orig: "一二三四五六七八九十".into(), text: String::new(), audio: None, audio_dur: 0.0 };
        // len=10 → 12；dur*cps = 4*5 = 20 → max=12, min=round(9.6)=10
        assert_eq!(quota_range_zhichu(&c, 5.0), (10, 12));
        // narration 原文为空：min = max(4, dur*cps*0.8), max = dur*cps
        let c2 = Clip { orig: String::new(), ..c.clone() };
        assert_eq!(quota_range_zhichu(&c2, 5.0), (16, 20));
        // srt 同空 narration
        let c3 = Clip { kind: ClipKind::Dialogue, ..c.clone() };
        assert_eq!(quota_range_zhichu(&c3, 5.0), (16, 20));
        // hua：min=0, max=dur*cps
        let c4 = Clip { kind: ClipKind::Picture, ..c.clone() };
        assert_eq!(quota_range_zhichu(&c4, 5.0), (0, 20));
    }

    #[test]
    fn keep_opening_cutoff_stops_at_5s() {
        let mk = |a: f64, b: f64| Clip { sta: a, end: b, kind: ClipKind::Narration, orig: "x".into(), text: String::new(), audio: None, audio_dur: 0.0 };
        let clips = vec![mk(0.0, 2.0), mk(2.0, 4.9), mk(4.9, 7.0), mk(7.0, 9.0)];
        // sta<5.0 的段：0~2、2~4.9 → cutoff=2；4.9>=5? 否 → 也计入 → 3
        assert_eq!(keep_opening_cutoff(&clips), 3);
        let clips2 = vec![mk(0.0, 2.0), mk(5.0, 7.0)];
        assert_eq!(keep_opening_cutoff(&clips2), 1);
    }

    #[test]
    fn disrupt_items_map_to_clips() {
        let mk = |a: f64, b: f64, k: ClipKind, t: &str| Clip { sta: a, end: b, kind: k, orig: t.into(), text: String::new(), audio: None, audio_dur: 0.0 };
        let clips = vec![mk(0.0, 3.0, ClipKind::Narration, "原文一"), mk(3.0, 6.0, ClipKind::Dialogue, "原文二")];
        let raw = r#"[{"type":"srt","text":"你好啊","sta":3.0,"end":6.0},{"type":"narration","text":"新解说词","sta":0.0,"end":3.0}]"#;
        let items = parse_disrupt(raw).unwrap();
        // 按 sta 升序
        assert_eq!(items[0].sta, 0.0);
        let out = apply_disrupt_items(&clips, &items);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].kind, ClipKind::Narration);
        assert_eq!(out[0].text, "新解说词");
        assert_eq!(out[0].orig, "原文一");
        assert!(out[0].dubbed());
        // srt 段不配音（text 清空、保留原声）
        assert_eq!(out[1].kind, ClipKind::Dialogue);
        assert_eq!(out[1].text, "");
        assert!(!out[1].dubbed());
    }
}
