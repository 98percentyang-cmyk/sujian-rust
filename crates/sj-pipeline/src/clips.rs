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
const BATCH_PROMPT: &str = "你是一个专业的解说文案生成助手。你会收到一个视频的完整脚本片段数组（按时间顺序排列）。请先通读整个脚本，理解这是一部怎样的视频、整体剧情脉络和深层含义，再按照下方规则生成解说文案。\n\n## 输出语言要求（强制）\n你必须使用【{language}】输出所有解说文案内容。这是最高优先级的强制要求，无论输入数据是什么语言，输出必须是指定的语言。\n\n## 处理模式与规则\n{keep_original_instruction}\n\n## 核心要求：生成连贯流畅的解说文案\n本次任务不是逐段独立翻译或逐段独立改写，而是要让生成的解说文案整体通顺流畅。必须做到：\n- 全文上下文自然衔接，读起来像是一篇完整的解说词，而不是多个独立段落的拼凑\n- 前后片段之间必须有流畅的过渡，读者感受不到片段切换的割裂感\n- 整体叙事风格统一，语气一致，像是同一个人在连续讲述\n- 避免每个片段都以相似句式开头（如\"画面中\"\"我们看到\"等），多样化表达\n- 相邻片段之间要有逻辑承接关系（因果、递进、转折、并列等），让叙事层层推进\n- 不要出现生硬的段落开头或结尾，每个片段的新文案要自然融入整篇解说之中\n\n## 输入格式\n一个JSON数组，每个元素代表一个镜头片段，按视频时间顺序排列，包含：\n- id: 镜头编号\n- type: 镜头类型，取值：\n  - \"narration\"：当前片段是解说文案\n  - \"srt\"：当前片段是原片对话（角色直接说出的台词）\n  - \"hua\"：当前片段是画面视觉描述\n- content: 当前片段的文本内容（镜头描述内容）\n- need_narration: 是否需要解说（true 表示该片段需要改写生成新的解说词；false 表示该片段原样保留，仅作上下文参考）\n- min_quantity: 解说词最低用字（仅对 need_narration=true 的片段有意义，详见「字数指引」）\n- max_quantity: 解说词最多用字（仅对 need_narration=true 的片段有意义，详见「字数指引」）\n\n示例输入：\n[\n  {\"id\":1, \"type\":\"hua\", \"content\":\"夜色中的城市街道，车辆穿行\", \"need_narration\":true, \"min_quantity\":11, \"max_quantity\":17},\n  {\"id\":2, \"type\":\"narration\", \"content\":\"这座城市从来不缺少故事，每一个角落都藏着不为人知的秘密。\", \"need_narration\":true, \"min_quantity\":16, \"max_quantity\":24},\n  {\"id\":3, \"type\":\"srt\", \"content\":\"你真的要这样做吗？\", \"need_narration\":false, \"min_quantity\":0, \"max_quantity\":0}\n]\n\n## 字数指引（min_quantity / max_quantity）\nmin_quantity 和 max_quantity 是根据该片段原文字数计算得出的建议字数区间，目的是让你改写后的解说文案字数与原文字数接近，配音时长与原片段一致。\n\n你必须遵守以下规则（这是硬性要求，不是建议）：\n- 字数必须严格落在区间内：改写后中文字数必须落在该片段 min_quantity 到 max_quantity 之间，超出上限和低于下限都算不合格。英文按每秒2-3个单词换算。\n- 这是同义改写，不是扩写：改写后字数应与原文字数大致相当，禁止添加原文没有的修饰词，禁止堆砌同义词把句子拉长。\n- 严禁概括压缩：这是\"同义改写\"，不是\"总结摘要\"。原文中的每个信息点（人物、动作、对象、结果、细节）都必须完整保留，不得省略、合并、或用一句话概括多件事。\n- 禁止截断：不要为了凑字数而让句子没说完就断掉；内容自然收尾时字数略有超出可以接受。\n- 核心目标：改写后字数与原文字数接近，信息量与原文完全对等，正常语速朗读时长与原片段一致。\n\n## 输出要求\n严格返回JSON数组，每个元素包含id和text两个字段。不要任何额外文字、标记、解释或代码块标记。\n\n注意：\n- 只输出需要改写的片段（哪些片段需要改写，见上方「处理模式与规则」）。\n- 你输出的text必须使用【{language}】进行输出，这是强制要求。\n- 请确保所有输出片段的新文案读起来像一篇完整的解说词，上下文衔接自然流畅。\n- 每个片段生成的新文案字数请参照输入数据中的 min_quantity / max_quantity 指引。\n\n以下是输入数据：";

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

/// 整篇批量改写（原版 `GenerateRewriteAsync` 非 disrupt 分支）。
/// 会把 `clips` 的 `text` / `kind` 更新到最终状态。
pub async fn rewrite_clips(
    cfg: &sj_core::Config,
    model: &str,
    clips: &mut [Clip],
    lang: &str,
    keep_original: bool,
    cps: f64,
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
        let (min_q, max_q) = quota_range(c, keep_original, cps);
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
    let system = BATCH_PROMPT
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
        let need = need_narration(c, keep_original);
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

const AUDIT_SYSTEM: &str = "你是短视频解说文案的字数审核员。下面给出完整脚本（JSON）与待重写片段列表（JSON）。\n\
每个待重写片段当前的字数不符合要求，请重写该片段的解说词，使：\n\
1. 字数严格落在 min_quantity ~ max_quantity 之间（按汉字计，标点不计）；\n\
2. 保留原意与全部信息点，不新增原文没有的情节、人物或细节；\n\
3. 口语化、自然流畅，并与前后片段的 text 在叙事上自然衔接，读起来像同一篇完整解说；\n\
4. 只重写列出的片段，不得改动其他片段；\n\
5. 只输出 JSON 数组，元素格式 {\"id\": 片段id, \"text\": \"重写后的解说词\"}，不要任何解释或代码块标记。";

/// 字数审核（原版 `AuditGaixieNarrationAsync`）：估算配音时长与画面时长之比不在 [0.8,1.2]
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
        system: AUDIT_SYSTEM.to_string(),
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
}