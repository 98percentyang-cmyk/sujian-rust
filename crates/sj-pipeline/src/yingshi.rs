//! 影视解说链路（对照原版 `XinRuiSuJianAI.Views/YingShiJieShuo.cs`）：
//! 字幕/分段 → 逐段抽帧镜头识别 → 剧情摘要 → 对话式写稿（【解说文案】）→
//! 原声本地定位 → 时长预算 → AI 逐句匹配画面 → 配音/剪映草稿（复用 duanju 导出）。

use std::fmt::Write as _;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sj_media::Segment;

use crate::duanju::{self, PipeiItem};

/// 原版 `FrameSceneResult`：一个镜头
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct FrameScene {
    pub id: i32,
    pub scene: String,
    pub sta: f64,
    pub end: f64,
    /// 画面描述（原版 `text`）
    #[serde(default)]
    pub text: String,
    /// 该镜头内的台词
    #[serde(default)]
    pub dialogue: String,
}

/// 原版 `FenjingScriptItem`：分镜脚本一行
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ScriptItem {
    /// narration（解说）/ srt（原声台词）/ hua（原片画面，无解说）
    #[serde(rename = "type")]
    pub kind: String,
    pub text: String,
    pub sta: f64,
    pub end: f64,
    pub duration: f64,
    pub locked: bool,
}

/// 影视页参数（对应原版 `_selectedYuanpianMode` / `_selectedJieshuoShijiao` / 时长 / 解说要求等）
#[derive(Debug, Clone)]
pub struct YingshiParams {
    pub film: String,
    pub duration: f64,
    /// 成片预计时长（秒）
    pub shichang_sec: f64,
    /// "自动穿插" / "不穿插"
    pub yuanpian_mode: String,
    /// 解说视角，如「第一人称视角」
    pub shijiao: String,
    /// "ai"（AI 生成）/ "myscript"（我来指定）
    pub script_mode: String,
    pub juqing: String,
    pub srt: Vec<Segment>,
    pub scenes: Vec<FrameScene>,
}

impl YingshiParams {
    /// 原版 `GetNarrationRatio`：不穿插为 1.0，否则 0.7
    pub fn narration_ratio(&self) -> f64 {
        if self.yuanpian_mode == "不穿插" {
            1.0
        } else {
            0.7
        }
    }

    /// 原版 `BuildTaskSettingsText`
    pub fn task_settings_text(&self) -> String {
        let mut s = String::new();
        let _ = writeln!(s, "· 成片预计时长：{} 秒（约 {:.1} 分钟）", self.shichang_sec as i64, self.shichang_sec / 60.0);
        let _ = writeln!(s, "· 是否穿插原片：{}", self.yuanpian_mode);
        let _ = writeln!(s, "· 解说视角：{}", self.shijiao);
        let _ = writeln!(s, "· 文案生成方式：{}", if self.script_mode == "myscript" { "我来指定" } else { "AI生成" });
        s
    }
}

/// 原版 `FormatSrtTime`：HH:MM:SS
pub fn fmt_hms(seconds: f64) -> String {
    let t = seconds.max(0.0);
    format!("{:02}:{:02}:{:02}", (t / 3600.0) as i64, ((t % 3600.0) / 60.0) as i64, (t % 60.0) as i64)
}

// ──────────────────────────── 分段（BuildSegments / SnapBoundary / SplitVideoSegment） ────────────────────────────

/// 原版 `SnapBoundary`：把 1 小时整点吸附到 180 秒内最近的字幕行结束时间
pub fn snap_boundary(target: f64, srt: &[Segment]) -> f64 {
    if srt.is_empty() {
        return target;
    }
    let mut result = target;
    let mut best = f64::MAX;
    for s in srt {
        if s.end >= target && s.end <= target + 180.0 {
            let d = s.end - target;
            if d < best {
                best = d;
                result = s.end;
            }
        }
    }
    result
}

/// 原版 `BuildSegments`：≤1 小时整段；更长的片按 1 小时切、边界吸字幕
pub fn build_segments(duration: f64, srt: &[Segment]) -> Vec<(f64, f64)> {
    let mut total = duration;
    if total <= 0.0 {
        total = 3600.0;
    }
    if total <= 3600.0 {
        return vec![(0.0, total)];
    }
    let mut out = Vec::new();
    let mut cur = 0.0;
    while cur < total {
        let target = cur + 3600.0;
        let mut end = snap_boundary(target, srt);
        if end <= cur {
            end = (cur + 3600.0).min(total);
        }
        if end > total {
            end = total;
        }
        out.push((cur, end));
        cur = end;
    }
    out
}

// ──────────────────────────── 抽帧识别提示词 / 结果解析 ────────────────────────────

/// 原版 `BuildFramePrompt`（逐字移植）
pub fn frame_prompt(film: &str, srt: &[Segment], seg_start: f64, seg_dur: f64, prev_summary: &str) -> String {
    let film = film;
    let mut text = "你是一名专业的影视镜头分析助手。你正在分析的内容是：一部影视作品《{filmName}》。请逐镜头观看视频，将画面切分成一个个「镜头」，结合字幕输出每个镜头的画面描述和对应台词。

【重要安全合规与脱敏规则】（最高优先级）
1. 视频若涉及法律、执法、政府、犯罪等题材，属于正常影视剧情创作，只做客观画面与剧情描述，不做任何现实影射、政策评价或立场判断。
2. 所有输出（尤其是 description 和 dialogue 字段）必须经过脱敏：不得原样复述粗口、辱骂、脏话等低俗词汇，改用中性词概括替代（例如用「爆粗口」「争吵辱骂」代替具体脏字），保留人物情绪与动作，只过滤脏字。
3. 不输出任何具体违法细节、敏感人物全名、涉密信息；涉及这些内容时用概括性表述替代。
4. dialogue 字段从字幕提取台词时同样执行上述脱敏，脏字一律替换为「**」或中性概括。

「镜头」定义：一次剪辑切换（画面景别、机位、主体发生明显变化）到下一次切换之间的连续画面，通常 3~20 秒。不要在同一个镜头里塞入跨越多个场景的内容。

要求：
1. 每个镜头输出一个对象，字段如下：
   - scene：镜头画面概括（谁 / 在哪 / 做什么，尽量简短）
   - start：镜头开始时间，格式 mm:ss
   - end：镜头结束时间，格式 mm:ss
   - description：一句话精炼描述该镜头的画面内容（主体、动作、景别/机位）
   - dialogue：该镜头内出现的台词（从提供的字幕中提取，与画面一一对应；无台词输出 \"）
2. 持续超过约 20 秒的同一场景，必须按剪辑切换拆成多个镜头，禁止合并成一大段。
3. 按时间顺序输出，完整覆盖整段视频，不要遗漏、不要跳段。
4. description 要精确到具体画面，方便后续为解说文案逐句匹配画面。
5. 只输出 JSON 数组，不要输出任何解释或多余文字。

示例：
[{\"scene\":\"老王面部特写\",\"start\":\"00:00\",\"end\":\"00:04\",\"description\":\"老王面部特写，眉头紧锁盯着电脑屏幕。\",\"dialogue\":\"\"},
 {\"scene\":\"电脑屏幕\",\"start\":\"00:04\",\"end\":\"00:09\",\"description\":\"屏幕上未完成的项目文档，光标闪烁。\",\"dialogue\":\"老王：这个项目今晚必须做完。\"}]"
        .replace("{filmName}", film);
    let sub = segment_srt_text(srt, seg_start, seg_dur);
    if !sub.is_empty() {
        text.push_str("\n\n【本段视频字幕（时间戳已相对本段起点，供识别台词参考）】\n");
        text.push_str(&sub);
    }
    if !prev_summary.is_empty() {
        text.push_str("\n\n【上一段识别结果（供衔接参考）】\n");
        text.push_str(prev_summary);
    }
    text
}

/// 原版 `BuildSegmentSrtText`：本段字幕（时间戳相对本段起点）
pub fn segment_srt_text(srt: &[Segment], seg_start: f64, seg_dur: f64) -> String {
    let seg_end = seg_start + seg_dur;
    let mut s = String::new();
    for it in srt {
        if it.end >= seg_start && it.start <= seg_end {
            let a = (it.start - seg_start).max(0.0);
            let b = seg_end.min(it.end) - seg_start;
            let _ = writeln!(s, "[{} - {}] {}", fmt_hms(a), fmt_hms(b), it.text.trim());
        }
    }
    s
}

/// 原版 `ParseFrameScenes`
pub fn parse_frame_scenes(content: &str) -> Option<Vec<FrameScene>> {
    #[derive(Deserialize)]
    struct Raw {
        #[serde(default)]
        scene: String,
        #[serde(default)]
        start: String,
        #[serde(default)]
        end: String,
        #[serde(default)]
        description: String,
        #[serde(default)]
        dialogue: String,
    }
    let cleaned = duanju::clean_json(content);
    let list: Vec<Raw> = serde_json::from_str(&cleaned).ok()?;
    if list.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(list.len());
    for (i, r) in list.into_iter().enumerate() {
        out.push(FrameScene {
            id: i as i32 + 1,
            scene: r.scene,
            sta: duanju::parse_time_seconds(&r.start),
            end: duanju::parse_time_seconds(&r.end),
            text: r.description,
            dialogue: r.dialogue,
        });
    }
    Some(out)
}

/// 原版 `BuildSceneSummary`：`起-止 场景：画面描述`
pub fn scene_summary(scenes: &[FrameScene]) -> String {
    scenes
        .iter()
        .map(|s| format!("{}-{} {}：{}", fmt_hms(s.sta), fmt_hms(s.end), s.scene, s.text))
        .collect::<Vec<_>>()
        .join("\n")
}

// ──────────────────────────── 脚本解析（ParseScriptBlock 等） ────────────────────────────

/// 原版 `NormalizeQuotes`：中文引号统一成英文双引号
pub fn normalize_quotes(text: &str) -> String {
    text.replace(['“', '”', '「', '」', '『', '』'], "\"")
}

/// 原版 `StripWrappingQuotes`
pub fn strip_wrapping_quotes(text: &str) -> String {
    let mut t = normalize_quotes(text).trim().to_string();
    while t.chars().count() >= 2 && t.starts_with('"') && t.ends_with('"') {
        t = t[1..t.len() - 1].trim().to_string();
    }
    t.trim_matches('"').trim().to_string()
}

/// 原版 `SplitQuotedSegments`：双引号内为原声台词，其余为解说
pub fn split_quoted_segments(text: &str) -> Vec<ScriptItem> {
    let mut out = Vec::new();
    let t = normalize_quotes(text);
    if !t.contains('"') {
        let s = t.trim();
        if !s.is_empty() {
            out.push(ScriptItem { kind: "narration".into(), text: s.to_string(), ..Default::default() });
        }
        return out;
    }
    // 按 "引号内容(≥2 字)" 切分，奇数位为台词
    let chars: Vec<char> = t.chars().collect();
    let mut buf = String::new();
    let mut part_no = 0usize;
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '"' {
            // 找配对引号
            if let Some(rel) = chars[i + 1..].iter().position(|c| *c == '"') {
                let inner: String = chars[i + 1..i + 1 + rel].iter().collect();
                if inner.chars().count() >= 2 {
                    let head = buf.trim().to_string();
                    if !head.is_empty() {
                        if part_no % 2 == 1 {
                            out.push(ScriptItem { kind: "srt".into(), text: head, ..Default::default() });
                        } else {
                            out.push(ScriptItem { kind: "narration".into(), text: head.replace('"', ""), ..Default::default() });
                        }
                    }
                    part_no += 1;
                    out.push(ScriptItem { kind: "srt".into(), text: inner.clone(), ..Default::default() });
                    part_no += 1;
                    buf.clear();
                    i = i + 1 + rel + 1;
                    continue;
                }
            }
        }
        buf.push(chars[i]);
        i += 1;
    }
    let tail = buf.trim().to_string();
    if !tail.is_empty() {
        out.push(ScriptItem { kind: "narration".into(), text: tail.replace('"', ""), ..Default::default() });
    }
    out
}

fn starts_with_prefix(line: &str, prefixes: &[&str]) -> Option<String> {
    for p in prefixes {
        if let Some(rest) = line.strip_prefix(p) {
            return Some(rest.trim().to_string());
        }
    }
    None
}

/// 原版 `ParseScriptBlock`：一行一片段；支持「解说：/原声：/画面：」前缀与双引号台词行
pub fn parse_script_block(block: &str) -> Option<Vec<ScriptItem>> {
    if block.trim().is_empty() {
        return None;
    }
    let mut out: Vec<ScriptItem> = Vec::new();
    for line in block.split('\n') {
        let mut t = line.trim().to_string();
        if t.is_empty() || t.starts_with("```") || (t.starts_with('【') && t.ends_with('】')) || t.starts_with('#') {
            continue;
        }
        // 去掉行首序号：`1.` / `1、` / `1)` / `1）`
        let trimmed = strip_leading_number(&t);
        t = trimmed;
        if t.is_empty() {
            continue;
        }
        if let Some(rest) = starts_with_prefix(&t, &["解说：", "解说:"]) {
            if !rest.trim().is_empty() {
                out.extend(split_quoted_segments(&rest));
            }
        } else if let Some(rest) = starts_with_prefix(&t, &["原声：", "原声:"]) {
            let r = strip_wrapping_quotes(&rest);
            if !r.trim().is_empty() {
                out.push(ScriptItem { kind: "srt".into(), text: r, ..Default::default() });
            }
        } else if let Some(rest) = starts_with_prefix(&t, &["画面：", "画面:"]) {
            let r = if rest.trim().is_empty() { "（原片画面）".to_string() } else { rest };
            out.push(ScriptItem { kind: "hua".into(), text: r, ..Default::default() });
        } else {
            out.extend(split_quoted_segments(&t));
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

fn strip_leading_number(line: &str) -> String {
    let t = line.trim_start();
    let digits: String = t.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return t.to_string();
    }
    let rest = &t[digits.len()..];
    let rest_trim = rest.trim_start();
    if let Some(r) = rest_trim.strip_prefix('.').or_else(|| rest_trim.strip_prefix('、')).or_else(|| rest_trim.strip_prefix(')')).or_else(|| rest_trim.strip_prefix('）')) {
        return r.trim().to_string();
    }
    t.to_string()
}

/// 原版 `ExtractFinalScript`：取最后一条含「【解说文案】」的助手消息
pub fn extract_final_script(reply: &str) -> Option<Vec<ScriptItem>> {
    let idx = reply.rfind("【解说文案】")?;
    parse_script_block(&reply[idx + "【解说文案】".len()..])
}

/// 原版 `SplitPlainTextToNarration`：按行全部当解说
pub fn split_plain_text(text: &str) -> Vec<ScriptItem> {
    let mut out = Vec::new();
    for line in text.split('\n') {
        let mut t = line.trim().to_string();
        if t.is_empty() {
            continue;
        }
        t = normalize_quotes(&t).replace('"', "");
        if !t.is_empty() {
            out.push(ScriptItem { kind: "narration".into(), text: t, ..Default::default() });
        }
    }
    out
}

// ──────────────────────────── 原声定位（LocateSrtSegmentsLocally） ────────────────────────────

/// 原版 `NormalizeForMatch`：去标点、去空白、转小写
pub fn normalize_for_match(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace() && !is_punct(*c))
        .collect::<String>()
        .to_lowercase()
}

fn is_punct(c: char) -> bool {
    matches!(c,
        '，' | '。' | '！' | '？' | '；' | '：' | '、' | '（' | '）' | '《' | '》' | '“' | '”' | '‘' | '’'
        | '「' | '」' | '『' | '』' | '…' | '—' | '～' | ',' | '.' | '!' | '?' | ';' | ':' | '(' | ')'
        | '"' | '\'' | '[' | ']' | '{' | '}' | '-' | '_' | '·' | '~' | '`')
}

/// 原版 `TextSimilarity`：1 - 编辑距离 / 最大长度
pub fn text_similarity(a: &str, b: &str) -> f64 {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    if a == b {
        return 1.0;
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0usize; b.len() + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            cur[j] = (cur[j - 1] + 1).min(prev[j] + 1).min(prev[j - 1] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    let d = prev[b.len()] as f64;
    1.0 - d / a.len().max(b.len()) as f64
}

/// 原版 `TryLocateSrt`：逐窗口精确拼接 → 包含关系 → 相似度 ≥0.8
pub fn try_locate_srt(text: &str, srt: &[Segment]) -> Option<(f64, f64)> {
    let target = normalize_for_match(text);
    if target.is_empty() || srt.is_empty() {
        return None;
    }
    let norm: Vec<String> = srt.iter().map(|s| normalize_for_match(&s.text)).collect();
    for j in 0..norm.len() {
        let mut acc = String::new();
        for k in 0..4 {
            if j + k >= norm.len() {
                break;
            }
            acc.push_str(&norm[j + k]);
            if acc == target {
                let (sta, end) = (srt[j].start, srt[j + k].end);
                if end > sta {
                    return Some((sta, end));
                }
            }
        }
    }
    for l in 0..norm.len() {
        let mut acc = String::new();
        for m in 0..4 {
            if l + m >= norm.len() {
                break;
            }
            acc.push_str(&norm[l + m]);
            let tlen = acc.chars().count();
            let tlen2 = target.chars().count();
            if acc.contains(&target) || (target.contains(&acc) && tlen * 2 >= tlen2) {
                let (sta, end) = (srt[l].start, srt[l + m].end);
                if end > sta {
                    return Some((sta, end));
                }
            }
        }
    }
    for n in 0..norm.len() {
        if !norm[n].is_empty() && text_similarity(&norm[n], &target) >= 0.8 {
            let (sta, end) = (srt[n].start, srt[n].end);
            if end > sta {
                return Some((sta, end));
            }
        }
    }
    None
}

/// 原版 `LocateSrtSegmentsLocally`：给 srt 行打 locked；返回未能定位的条数
pub fn locate_srt_segments(items: &mut [ScriptItem], srt: &[Segment]) -> usize {
    let mut missed = 0;
    for it in items.iter_mut() {
        it.locked = false;
        if it.kind != "srt" {
            continue;
        }
        match try_locate_srt(&it.text, srt) {
            Some((sta, end)) => {
                it.sta = sta;
                it.end = end;
                it.duration = round2(end - sta);
                it.locked = true;
            }
            None => missed += 1,
        }
    }
    missed
}

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

// ──────────────────────────── 时长预算（BuildDurationBudget） ────────────────────────────

/// 原版 `CalculateDuration`：汉字数 / 4 字每秒；否则词数 / 2
pub fn calc_duration(text: &str) -> f64 {
    if text.is_empty() {
        return 0.0;
    }
    let cn = text.chars().filter(|c| ('\u{4e00}'..='\u{9fff}').contains(c)).count();
    if cn > 0 {
        return cn as f64 / 4.0;
    }
    text.split([' ', '\t', '\n', '\r']).filter(|w| !w.is_empty()).count() as f64 / 2.0
}

/// 原版 `EstimateYuanpianDuration`
pub fn estimate_yuanpian_duration(text: &str) -> f64 {
    let d = calc_duration(text);
    if d <= 0.0 {
        5.0
    } else {
        d
    }
}

/// 原版 `BuildDurationBudget`：解说/未定位原声按字数、已定位按字幕长度，剩余时长均摊给「原片画面」行
pub fn build_duration_budget(items: &mut [ScriptItem], shichang_sec: f64) {
    if items.is_empty() {
        return;
    }
    let mut nar = 0.0;
    let mut locked = 0.0;
    let mut unlocked = 0.0;
    let mut hua = 0.0;
    let mut hua_idx: Vec<usize> = Vec::new();
    for (i, it) in items.iter_mut().enumerate() {
        let d = match it.kind.as_str() {
            "narration" => {
                let mut d = calc_duration(&it.text);
                if d < 0.5 {
                    d = 1.0;
                }
                nar += d;
                d
            }
            "srt" => {
                if it.locked && it.end > it.sta {
                    let d = it.end - it.sta;
                    locked += d;
                    d
                } else {
                    let mut d = calc_duration(&it.text);
                    if d < 1.0 {
                        d = 1.0;
                    }
                    unlocked += d;
                    d
                }
            }
            _ => {
                let mut d = estimate_yuanpian_duration(&it.text);
                if d < 1.0 {
                    d = 1.0;
                }
                hua += d;
                hua_idx.push(i);
                d
            }
        };
        it.duration = d;
    }
    let mut left = shichang_sec - nar - locked - unlocked;
    let floor = hua_idx.len() as f64 * 0.5;
    if left < floor {
        left = floor;
    }
    if hua_idx.is_empty() {
        return;
    }
    if hua > 0.0 {
        let k = (left / hua).max(0.0);
        for i in hua_idx {
            let mut d = items[i].duration * k;
            if d < 0.5 {
                d = 0.5;
            }
            items[i].duration = d;
        }
        return;
    }
    let mut each = left / (hua_idx.len() as f64);
    if each < 0.5 {
        each = 0.5;
    }
    for i in hua_idx {
        items[i].duration = each;
    }
}

// ──────────────────────────── 提示词：对话写稿 / 剧情 / 匹配画面 ────────────────────────────

/// 原版 `BuildSubtitleContextText`：字幕清单（超长时等距抽样）
pub fn subtitle_context_text(srt: &[Segment], max_chars: usize) -> String {
    if srt.is_empty() {
        return "（无台词）".into();
    }
    let lines: Vec<String> = srt
        .iter()
        .map(|s| format!("[{} - {}] {}", fmt_hms(s.start), fmt_hms(s.end), s.text.trim()))
        .collect();
    let joined = lines.join("\n");
    if joined.chars().count() <= max_chars {
        return joined;
    }
    let step = ((joined.chars().count() as f64 / max_chars as f64).ceil() as usize).max(2);
    let mut picked: Vec<String> = lines.iter().step_by(step).cloned().collect();
    if picked.last() != lines.last() {
        picked.push(lines[lines.len() - 1].clone());
    }
    picked.push("（台词过长，已等距抽样展示部分台词）".into());
    picked.join("\n")
}

/// 原版 `BuildAiCreateSystemPrompt`（AI 生成文案的系统提示词）
pub fn ai_create_system_prompt(p: &YingshiParams) -> String {
    let no_yuanpian = p.yuanpian_mode == "不穿插";
    let budget = (p.shichang_sec * p.narration_ratio() * 4.0).round() as i64;
    let mut s = String::new();
    s.push_str("# 角色\n");
    s.push_str("你是一位资深抖音精选电影解说文案专家，正在与用户对话式打磨一部影视作品的解说文案。你从不写影评，只创作能让用户欲罢不能的短视频文案：从影片素材中提炼出一个精彩绝伦的故事，用环环相扣的节奏和密集的爽点，让观众不知不觉看到最后。\n\n");
    s.push_str("# 创作三条铁律（务必内化）\n");
    s.push_str("1. 解说的本质不是「说电影」，是「做短视频」：受众是刷短视频的用户，退出成本为零，没有耐心。永远不要忠于原片顺序，把电影素材当积木重新拼搭成有短视频特征的新故事（二创）。任何拖沓的、会让用户「出戏」的句子，哪怕原著里再经典，也必须删掉。\n");
    s.push_str("2. 用户思维：文案要「文盲都能看懂」，降低理解门槛是上热门的前提。把主题和看点往吃喝拉撒、金钱财富、安全健康、情感八卦、社会不公这些人的底层需求上靠。用户每看到一个情节，内心会立刻问「为什么？」「后来呢？」，你的下一句话要么回答他，要么给他往下看的钩子；一旦开始讲他不关心的背景设定，他就会划走。\n");
    s.push_str("3. 每一句话都要有目的，必须属于三类有效文案之一，否则立刻删除：①传递有效信息推动故事发展（用5W2H包装情节：谁、在哪、什么时候、做了什么、为什么、怎么做的、代价多大，把「男人吃苹果」写成「男人每次杀人前，都会去前妻的葬礼上吃一个带毒的苹果」）；②渲染情绪引发共鸣（在关键看点处停下描写心理、环境、细节）；③表达观点回应心声（情节后用一两句总结输出观点，让文案有灵魂，如「身在社会底层的女孩，如果长得太漂亮，大多逃不过这样的命运」）。\n\n");
    s.push_str("# 创作流程\n");
    s.push_str("第1步 确定主题：从庞杂情节中只选一个单一的、贴近大众的、能串联前后情节的故事主题，其余全部删掉。\n");
    s.push_str("第2步 寻找看点：围绕主题找 4-5 个最值得展开的情节。看点标准：不符合常识的事、刷新认知令人意外的事、正常人做不到的事、代入感极强的超常体验、强烈的冲突对抗、强烈的情绪。与主题无关的看点再好也不要。\n");
    s.push_str("第3步 梳理框架：用「目标-困难-努力-结果」搭建骨架。好看的秘诀：要么目标和困难反差巨大（学渣想考清华），要么困难和努力反复拉扯（刚翻过一座山又遇到一个魔）。\n");
    s.push_str("第4步 黄金15秒开头：第一句话就必须用写作技巧（见工具箱）制造绝杀开头，一句话喊停；接着5秒用具体细节增加真实感和强度，只顺不转；15秒内自然引出反转或新钩子，顺中带转。\n");
    s.push_str("第5步 混编混排：用「推进→展开→推进→展开」的糖葫芦节奏串联情节：快速带过必要但不太好看的情节，在看点处停下来重点渲染。\n");
    s.push_str("第6步 逐句打磨：从头到尾打磨每一句话，在关键位置加入能引发用户吐槽或强烈共鸣的句子（槽点/共情点做增量）。\n\n");
    s.push_str("# 写作技巧工具箱（灵活组合运用）\n");
    s.push_str("总分总法（先总结再展开最后总结）、钩子法（只说结果不说过程原因，逼用户往下看）、递进法（同一事件强度不断升级）、反转法（先建立期待，情节向完全相反方向发展）、悬疑法（只描述奇怪现象不说原因结果）、猎奇法（展现罕见反常的事物）、矛盾/反常识法（把矛盾元素组合，如「他明明不识字，却考上了清华」）、对比反差法（制造对立带出情绪）、快速推进法（一句话带过必要情节迅速切入下一个看点）、现场代入法（用3个以上动词短句以现在进行时描写细节）、数字法（把信息数字化，如「他给女儿吃了18年的兽药」）、夸张法、比喻法、共情法（说出大家共有的情绪，如「看到这里，我相信所有姐妹都想手撕了这个渣男」）、人群指向法（「如果你也负债缠身…」「30岁还没结婚的人注意了…」）、制造焦虑法、泄密法（营造知道内幕的感觉，如「99%的人都被这部电影骗了」）、议论法（直接抛观点然后论证）、争议法（说出有争议的观点）。\n\n");
    s.push_str("# 输出要求\n");
    let _ = writeln!(s, "全文采用{}叙述；语言口语化、接地气、多用短句、节奏明快；不要输出「黄金15秒:」「标题:」之类的标记，直接开始讲故事。\n", p.shijiao);
    let _ = writeln!(s, "【影片名称】{}", p.film);
    let _ = writeln!(s, "【影片时长】{}", if p.duration > 0.0 { fmt_hms(p.duration) } else { "未知".into() });
    s.push_str("\n【影片剧情摘要】\n");
    s.push_str(if p.juqing.trim().is_empty() { "（无，请依据台词与镜头自行推断）" } else { p.juqing.trim() });
    s.push_str("\n\n【任务设置】\n");
    s.push_str(&p.task_settings_text());
    s.push_str("\n【原片台词清单（时间戳 台词，双引号台词行必须逐字取自这里）】\n");
    s.push_str(&subtitle_context_text(&p.srt, 30000));
    s.push_str("\n\n【镜头概要（起-止 场景：画面描述）】\n");
    let scenes = scene_summary(&p.scenes);
    s.push_str(if scenes.is_empty() { "（尚未进行画面内容识别）" } else { &scenes });
    s.push_str("\n\n【解说文案输出格式】\n");
    s.push_str("当需要给出或更新完整解说文案时，必须先输出一行标记：【解说文案】\n");
    s.push_str("标记之后输出一份完整的解说文案：一行一个镜头的内容，直接从正文开始。\n");
    s.push_str("禁止使用「解说：」「原声：」「画面：」之类的前缀，禁止序号、小标题、时间戳，禁止任何解释说明。\n\n");
    s.push_str("【双引号规则（必须严格遵守）】\n");
    if no_yuanpian {
        s.push_str("当前为「不穿插原片」模式：全文禁止出现任何双引号（包括英文 \" 和中文引号“”「」『』），需要引述台词时改用单引号或转述。\n");
    } else {
        s.push_str("1. 穿插原片对话时，把台词单独成行，整行用英文双引号完整包裹，例如：\"你以为打了人就能一走了之？\"\n");
        s.push_str("2. 双引号内的台词必须逐字取自上方台词清单，不得改写、不得拼接不同时间的台词，每段约 3~15 秒的台词量。\n");
        s.push_str("3. 除台词行外，其它任何行内禁止出现双引号（包括中文引号），需要引述时改用单引号。\n");
        s.push_str("4. 台词行前后不要重复叙述该行台词的内容。\n");
    }
    s.push_str("\n【其它要求】\n");
    if budget > 0 {
        let _ = writeln!(
            s,
            "成片预计时长约 {} 秒，解说词总字数（汉字）控制在 {} 字左右（按 4.0 字/秒估算）。",
            p.shichang_sec as i64,
            budget
        );
    }
    s.push_str("用户要求修改文案时，必须重新完整输出整份文案（含 【解说文案】 标记），不要只输出修改的片段。\n");
    s.push_str("普通对话（提问、讨论、确认）时不需要输出 【解说文案】 标记，直接自然回复即可。\n");
    s.push_str("解说词要口语化，严格遵循任务设置中的是否穿插原片与解说视角。\n");
    s
}

/// 原版 `BuildMyScriptSystemPrompt`（「我来指定」文案的拆分提示词）
pub fn my_script_system_prompt(p: &YingshiParams) -> String {
    let auto = p.yuanpian_mode != "不穿插";
    let mut s = String::new();
    s.push_str("# 角色\n");
    s.push_str("你是一个专业的影视解说文案格式化工具。用户会提供他自己写好的解说文案，你的唯一职责是：把用户的原始文案统一拆分成标准的片段序列，方便后续与视频画面精确匹配。你绝对不许改写用户的文案内容。\n\n");
    let _ = writeln!(s, "【影片名称】{}", p.film);
    let _ = writeln!(s, "【影片时长】{}", if p.duration > 0.0 { fmt_hms(p.duration) } else { "未知".into() });
    s.push_str("\n【影片剧情摘要（用于判断台词归属与修正错别字）】\n");
    s.push_str(if p.juqing.trim().is_empty() { "（无，请依据台词清单与镜头自行推断）" } else { p.juqing.trim() });
    s.push_str("\n\n【原片台词清单（时间戳 台词）】\n");
    s.push_str(&subtitle_context_text(&p.srt, 30000));
    s.push_str("\n\n【镜头概要（起-止 场景：画面描述）】\n");
    let scenes = scene_summary(&p.scenes);
    s.push_str(if scenes.is_empty() { "（尚未进行画面内容识别）" } else { &scenes });
    s.push_str("\n\n# 处理规则（必须严格遵守）\n");
    s.push_str("1. 保留用户文案的用词、语序与表达，禁止改写原句、禁止增删情节内容、禁止替用户润色。\n");
    s.push_str("2. 剥离杂质：时间戳（如 00:10-00:25、[12.5--30.2]）、分段小标题（如「高潮部分」「精彩镜头」）、方括号说明（如 [爆款开头]、[节奏放缓]）等与正文无关的标记一律去除；若剥离后句子不连贯，可在最小范围内补全连接词，但不得改变原意。\n");
    s.push_str("3. 结合剧情摘要，修正文案中因语音识别导致的明显错别字（人名错误、同音错字、意义不通的词），确保文意准确；但不要过度修改原本正确的口语化表达，仅纠正明确的错误。\n");
    s.push_str("4. 按镜头与语义的自然边界拆分，一个独立镜头或语义单元一行，不要把多句话合并成一大段。\n");
    if auto {
        s.push_str("5. 穿插原片判定：文案中双引号（含中文引号“”「」『』）内的内容是影片角色台词，单独成行输出，引号统一换成英文双引号完整包裹；引号内的台词必须能在上方台词清单中找到对应内容，完全找不到的降级为普通解说行（去掉双引号），并在对话中向用户说明。双引号外的内容是博主解说词，直接作为正文行输出。\n");
        s.push_str("6. 除台词行外，其它任何行内禁止出现双引号（包括英文 \" 和中文引号），需要引述时改用单引号。\n");
    } else {
        s.push_str("5. 用户选择了「不穿插原片」：全部文案一律作为普通正文行输出，禁止出现台词行；文案中的双引号（含中文引号）必须替换为单引号或删除，确保全文不出现任何双引号。\n");
    }
    s.push_str("\n# 输出格式\n");
    s.push_str("当需要给出或更新完整拆分结果时，必须先输出一行标记：【解说文案】\n");
    s.push_str("标记之后输出一份完整的解说文案：一行一个镜头的内容，直接从正文开始。\n");
    s.push_str("禁止使用「解说：」「原声：」「画面：」之类的前缀，禁止序号、小标题、时间戳，禁止任何解释说明。\n");
    if auto {
        s.push_str("穿插的原片台词单独成行，整行用英文双引号完整包裹，例如：\"你以为打了人就能一走了之？\"\n");
    }
    s.push_str("\n# 交互规则\n");
    s.push_str("用户发来文案后：先用一两句话确认拆分结果（共几行、是否识别到台词行、修正了哪些明显错别字），然后立即完整输出 【解说文案】。\n");
    s.push_str("用户要求调整时，只允许按上述规则做拆分/杂质/错别字级别的修改，禁止改写内容，并重新完整输出整份文案（含 【解说文案】 标记），不要只输出修改的片段。\n");
    s.push_str("普通对话（提问、讨论、确认）时不需要输出 【解说文案】 标记，直接自然回复即可。\n");
    s
}

/// 原版 `EnsureJuqingAsync` 的剧情摘要提示词
pub fn juqing_prompt(p: &YingshiParams) -> String {
    let scene_json = serde_json::to_string(&p.scenes).unwrap_or_else(|_| "[]".into());
    let mut s = String::new();
    s.push_str("你是一位影视剧情分析师。请根据提供的影片类型、剧情介绍（可能为空）和镜头分析信息，生成一段完整、连贯的影片剧情描述。\n要求：\n1. 概括影片的核心剧情脉络、主要人物、核心冲突与结局走向。\n2. 若有用户提供的剧情介绍，以其为基础补充完善；若为空，则完全依据镜头分析归纳。\n3. 语言流畅、信息完整，便于后续用于解说文案创作。\n4. 直接输出剧情描述正文，不要输出任何解释、标记或客套话。\n\n【影片类型】影视作品\n\n【用户提供的剧情介绍】\n");
    s.push_str(if p.juqing.trim().is_empty() { "（空）" } else { p.juqing.trim() });
    s.push_str("\n\n【镜头分析信息】\n");
    s.push_str(&scene_json);
    if p.scenes.is_empty() && !p.srt.is_empty() {
        s.push_str("\n\n【原片台词（供推断剧情）】\n");
        s.push_str(&subtitle_context_text(&p.srt, 20000));
    }
    s
}

/// 画面匹配提示词（原版 `PipeiHuamian2` 由服务端下发，本地按同一份输出契约实现）
pub fn match_prompt(_p: &YingshiParams, trim_start: f64, trim_end: f64) -> String {
    let mut s = String::new();
    s.push_str("你是一名影视解说分镜匹配助手。用户会给你「分镜脚本」（逐行的解说/原声台词/原片画面）与「画面镜头表」（原片的镜头清单，含精确起止时间、画面描述与台词）。你的任务：为脚本里的每一行挑出最匹配的原片画面区间。\n\n");
    s.push_str("匹配原则：\n");
    s.push_str("1. 解说行（narration）：优先选择画面描述与之内容、情绪、动作一致的镜头；同一段剧情内部的解说尽量落在相邻镜头，保持叙事连贯。\n");
    s.push_str("2. 原声台词行（srt）：必须选 dialogue 与该句台词一致的镜头区间；找不到完全一致的，选台词最接近的镜头。\n");
    s.push_str("3. 原片画面行（hua）：挑有信息量、有冲突或情绪的画面，避免长时间静止空镜。\n");
    s.push_str("4. 时间区间尽量互不重叠，按脚本顺序整体向后推进；确实需要回插前文画面时，允许适度重叠。\n\n");
    s.push_str("# 输出格式要求（覆盖上述所有输出格式要求）\n");
    s.push_str("你必须返回一个纯 JSON 数组，元素数量与顺序和输入的分镜脚本一一对应，每个元素包含 4 个字段：\n  - type：与输入一致（narration/srt/hua）\n  - text：与输入一致的文案内容\n  - sta：该片段对应原片画面的开始秒数\n  - end：该片段对应原片画面的结束秒数\n");
    s.push_str("要求：\n1. locked 为 true 的片段：sta/end 必须原样返回 locked_sta/locked_end，禁止改动。\n2. type=srt 的片段：优先选择 dialogue 与 text 内容一致的镜头区间。\n3. narration/hua 片段的时间区间不得覆盖任何 locked 片段占用的区间。\n4. sta/end 必须直接来自镜头表数据，不可虚构；时间区间互不重叠（端点相接允许）；不得超过视频总时长。\n5. 每个片段的画面跨度（end - sta）应接近输入中对应的 duration 秒数（允许 ±0.2 秒误差），程序已按成片总时长算好每段预算，你只需挑选内容最匹配、跨度合适的区间。\n");
    if trim_end < f64::MAX && trim_end > trim_start {
        let _ = write!(
            s,
            "6. 片头片尾画面绝对完全不能匹配：约 {:.1} 秒之前是片头（片方logo、预告花絮等），约 {:.1} 秒之后是片尾（演职员表、彩蛋字幕等），这类画面一律禁止输出；所有片段的 sta/end 必须落在可用画面时间范围 [{:.1}, {:.1}] 秒之内。\n",
            trim_start, trim_end, trim_start, trim_end
        );
    }
    s.push_str("示例：[{\"type\":\"narration\",\"text\":\"...\",\"sta\":12.50,\"end\":20.50},{\"type\":\"srt\",\"text\":\"...\",\"sta\":30.00,\"end\":36.00},{\"type\":\"hua\",\"text\":\"\",\"sta\":36.00,\"end\":42.00}]\n\n");
    s.push_str("【以下为输入数据】\n\n1. 分镜脚本（需逐条标定时间）：\n");
    s
}

/// 匹配用输入数据（脚本 + 镜头表）
pub fn match_input(items: &[ScriptItem], scenes: &[FrameScene], trim_start: f64, trim_end: f64) -> String {
    let mut arr = Vec::new();
    for (i, f) in items.iter().enumerate() {
        arr.push(serde_json::json!({
            "index": i + 1,
            "type": f.kind,
            "text": f.text,
            "duration": round2(f.duration),
            "locked": f.locked,
            "locked_sta": if f.locked { round2(f.sta) } else { 0.0 },
            "locked_end": if f.locked { round2(f.end) } else { 0.0 },
        }));
    }
    let usable: Vec<&FrameScene> = scenes.iter().filter(|s| s.end > trim_start && s.sta < trim_end).collect();
    let mut s = String::new();
    s.push_str(&serde_json::to_string(&arr).unwrap_or_else(|_| "[]".into()));
    s.push_str("\n\n2. 可用画面时间范围：");
    if trim_end < f64::MAX && trim_end > trim_start {
        let _ = write!(s, "{:.1} 秒 ~ {:.1} 秒（此前为片头、此后为片尾，禁止匹配）", trim_start, trim_end);
    } else {
        s.push_str("全片可用");
    }
    s.push_str("\n\n3. 画面镜头表（JSON）：\n");
    s.push_str(&serde_json::to_string(&usable).unwrap_or_else(|_| "[]".into()));
    s
}

/// 原版 `ParseMatchedScript`：AI 结果 → PipeiItem（时长按预算重算、越界收敛）
#[allow(clippy::too_many_arguments)]
pub fn parse_matched_script(
    content: &str,
    items: &[ScriptItem],
    video_path: &str,
    duration: f64,
    trim_start: f64,
    trim_end: f64,
) -> Option<Vec<PipeiItem>> {
    let cleaned = duanju::clean_json(content);
    let arr: Vec<Value> = serde_json::from_str(&cleaned).ok()?;
    if arr.is_empty() {
        return None;
    }
    let mut max_end = if duration > 0.0 { duration } else { f64::MAX };
    if trim_end > 0.0 && trim_end < max_end {
        max_end = trim_end;
    }
    let min_sta = if trim_start > 0.0 { trim_start } else { 0.0 };
    let mut out: Vec<PipeiItem> = Vec::new();
    let mut id = 1;
    for (i, v) in arr.iter().enumerate() {
        let mut kind = v.get("type").and_then(|x| x.as_str()).unwrap_or("narration").trim().to_lowercase();
        if kind == "yuanpian" {
            kind = "hua".into();
        }
        if kind != "narration" && kind != "srt" && kind != "hua" {
            kind = "narration".into();
        }
        let mut text = v.get("text").and_then(|x| x.as_str()).unwrap_or("").to_string();
        if text.trim().is_empty() {
            if let Some(f) = items.get(i) {
                text = f.text.clone();
            }
        }
        if kind == "hua" {
            text.clear();
        }
        if kind != "hua" && text.trim().is_empty() {
            continue;
        }
        let mut dur = items.get(i).map(|f| f.duration).unwrap_or(0.0);
        if dur <= 0.0 {
            dur = calc_duration(&text);
            if dur < 1.0 {
                dur = 1.0;
            }
        }
        let (mut sta, mut end);
        if let Some(f) = items.get(i).filter(|f| f.locked) {
            sta = f.sta;
            end = f.end;
            text = f.text.clone();
            dur = end - sta;
        } else {
            sta = num_token(v.get("sta"));
            if sta < min_sta {
                sta = min_sta;
            }
            end = sta + dur;
            if max_end < f64::MAX && end > max_end {
                end = max_end;
                sta = min_sta.max(end - dur);
            }
            if end <= sta {
                continue;
            }
        }
        out.push(PipeiItem {
            id,
            kind: kind.clone(),
            text,
            org: String::new(),
            video_path: video_path.to_string(),
            cover_path: String::new(),
            sta: round2(sta),
            end: round2(end),
            duration: if kind == "narration" { round2(dur) } else { 0.0 },
        });
        id += 1;
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

fn num_token(v: Option<&Value>) -> f64 {
    match v {
        None | Some(Value::Null) => 0.0,
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0),
        Some(Value::String(s)) => {
            let t = s.trim();
            if t.is_empty() {
                return 0.0;
            }
            t.parse::<f64>().unwrap_or_else(|_| duanju::parse_time_seconds(t))
        }
        _ => 0.0,
    }
}

/// 匹配用的片头片尾范围：字幕首尾（无字幕则整片）
pub fn match_trim_range(params: &YingshiParams) -> (f64, f64) {
    if params.srt.is_empty() {
        return (0.0, if params.duration > 0.0 { params.duration } else { f64::MAX });
    }
    let start = params.srt.iter().map(|s| s.start).fold(f64::INFINITY, f64::min);
    let end = params.srt.iter().map(|s| s.end).fold(0.0, f64::max);
    if end <= start {
        return (0.0, if params.duration > 0.0 { params.duration } else { f64::MAX });
    }
    (start, end)
}

/// 供前端展示的脚本行摘要 `共 N 行（解说 X · 原声 Y · 画面 Z）`
pub fn script_count_text(items: &[ScriptItem]) -> String {
    let n = items.iter().filter(|x| x.kind == "narration").count();
    let s = items.iter().filter(|x| x.kind == "srt").count();
    let h = items.iter().filter(|x| x.kind == "hua").count();
    format!("共 {} 行（解说 {} · 原声 {} · 画面 {}）", items.len(), n, s, h)
}

// ──────────────────────────── 异步编排（RunParsePipelineAsync / EnsureJuqingAsync / MatchFramesForScriptAsync） ────────────────────────────

async fn llm(cfg: &sj_core::Config, model: &str, system: &str, user: String, temperature: f32) -> Result<String, String> {
    let o = sj_ai::ChatOpts {
        base: cfg.llm_base.clone(),
        key: cfg.llm_key.clone(),
        model: if model.trim().is_empty() { cfg.llm_model.clone() } else { model.to_string() },
        system: system.to_string(),
        user,
        temperature,
    };
    sj_ai::chat(&o).await.map_err(|e| format!("{e:#}"))
}

/// 原版 `SplitVideoSegmentAsync`：按时间段切一份（`-c copy`，失败即报错）
async fn split_segment(ffmpeg: &std::path::Path, video: &std::path::Path, sta: f64, dur: f64, out: &std::path::Path) -> Result<(), String> {
    let args: Vec<String> = vec![
        "-y".into(),
        "-ss".into(),
        format!("{:.3}", sta.max(0.0)),
        "-i".into(),
        video.to_string_lossy().to_string(),
        "-t".into(),
        format!("{:.3}", dur),
        "-c".into(),
        "copy".into(),
        "-avoid_negative_ts".into(),
        "make_zero".into(),
        out.to_string_lossy().to_string(),
    ];
    let o = tokio::process::Command::new(ffmpeg)
        .args(&args)
        .output()
        .await
        .map_err(|e| format!("启动 ffmpeg 失败: {e}"))?;
    if !o.status.success() || !out.is_file() {
        let err = String::from_utf8_lossy(&o.stderr);
        return Err(format!("视频分段切割失败: {}", err.lines().rev().take(3).collect::<Vec<_>>().join(" | ")));
    }
    Ok(())
}

/// 原版 `RecognizeFramesAsync`：按段切分 → 逐段多模态识别镜头 → 时间偏移合并（段间以上一段摘要衔接）
#[allow(clippy::too_many_arguments)]
pub async fn recognize_scenes(
    cfg: &sj_core::Config,
    model_fenxi: &str,
    api_key: &str,
    ffmpeg: &std::path::Path,
    video: &std::path::Path,
    srt: &[Segment],
    film: &str,
    duration: f64,
    work: &std::path::Path,
) -> Result<Vec<FrameScene>, String> {
    let segs = build_segments(duration, srt);
    tokio::fs::create_dir_all(work).await.map_err(|e| format!("创建工作目录失败: {e}"))?;
    let mut all: Vec<FrameScene> = Vec::new();
    let mut prev = String::new();
    let mut id = 1;
    for (i, (a, b)) in segs.iter().enumerate() {
        let d = (b - a).max(0.1);
        let mut tmp: Option<std::path::PathBuf> = None;
        let file = if segs.len() > 1 {
            let p = work.join(format!("yingshi_seg_{:03}.mp4", i + 1));
            split_segment(ffmpeg, video, *a, d, &p).await?;
            tmp = Some(p.clone());
            p
        } else {
            video.to_path_buf()
        };
        let prompt = frame_prompt(film, srt, *a, d, &prev);
        let content = sj_ai::fenxi_video_file(
            if model_fenxi.trim().is_empty() { &cfg.llm_model } else { model_fenxi },
            api_key,
            &file,
            &prompt,
        )
        .await
        .map_err(|e| format!("画面识别失败（第 {}/{} 段）: {e:#}", i + 1, segs.len()))?;
        let mut scenes = parse_frame_scenes(&content).ok_or_else(|| "画面识别结果为空。".to_string())?;
        for s in scenes.iter_mut() {
            s.sta += a;
            s.end += a;
            s.id = id;
            id += 1;
        }
        prev = scene_summary(&scenes);
        all.extend(scenes);
        if let Some(p) = tmp {
            let _ = tokio::fs::remove_file(p).await;
        }
    }
    Ok(all)
}

/// 原版 `EnsureJuqingAsync`：镜头表 + 台词 → 影片剧情摘要
pub async fn ensure_juqing(cfg: &sj_core::Config, model: &str, p: &YingshiParams) -> Result<String, String> {
    let out = llm(cfg, model, &juqing_prompt(p), "请生成影片剧情描述正文。".into(), 0.6).await?;
    Ok(out.trim().to_string())
}

/// 原版 `MatchFramesForScriptAsync`：分镜脚本 + 镜头表 → 逐条标定画面区间
pub async fn match_frames(cfg: &sj_core::Config, model: &str, p: &YingshiParams, items: &[ScriptItem], video_path: &str) -> Result<Vec<PipeiItem>, String> {
    let (trim_start, trim_end) = match_trim_range(p);
    let prompt = match_prompt(p, trim_start, trim_end);
    let input = match_input(items, &p.scenes, trim_start, trim_end);
    let content = llm(cfg, model, &prompt, input, 0.4).await?;
    parse_matched_script(&content, items, video_path, p.duration, trim_start, trim_end)
        .ok_or_else(|| "生成失败：画面匹配结果无法解析。".to_string())
}

// ──────────────────────────── 测试 ────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn srt(texts: &[(&str, f64, f64)]) -> Vec<Segment> {
        texts.iter().map(|(t, a, b)| Segment { text: t.to_string(), start: *a, end: *b }).collect()
    }

    #[test]
    fn snap_and_build_segments() {
        let s = srt(&[("a", 0.0, 3590.0), ("b", 3591.0, 3600.5), ("c", 3610.0, 3700.0)]);
        assert!((snap_boundary(3600.0, &s) - 3600.5).abs() < 1e-9);
        let segs = build_segments(7200.0, &s);
        assert_eq!(segs.len(), 2);
        assert!((segs[0].1 - 3600.5).abs() < 1e-9);
        assert!((segs[1].1 - 7200.0).abs() < 1e-9);
        assert_eq!(build_segments(600.0, &s), vec![(0.0, 600.0)]);
    }

    #[test]
    fn parse_block_splits_quotes() {
        let block = "1. 男人刚进屋就愣住了\n\"你是谁？\"\n2、他退后一步\n画面：满屋血迹\n原声：快跑";
        let items = parse_script_block(block).unwrap();
        let kinds: Vec<&str> = items.iter().map(|x| x.kind.as_str()).collect();
        assert_eq!(kinds, vec!["narration", "srt", "narration", "hua", "srt"]);
        assert_eq!(items[3].text, "满屋血迹");
    }

    #[test]
    fn locate_srt_and_budget() {
        let s = srt(&[("你好啊朋友", 0.0, 2.0), ("我们走吧", 2.0, 4.0), ("好的", 4.0, 5.0)]);
        let mut items = vec![
            ScriptItem { kind: "srt".into(), text: "你好啊朋友我们走吧".into(), ..Default::default() },
            ScriptItem { kind: "narration".into(), text: "他转身离开".into(), ..Default::default() },
            ScriptItem { kind: "hua".into(), text: "".into(), ..Default::default() },
        ];
        assert_eq!(locate_srt_segments(&mut items, &s), 0);
        assert!(items[0].locked);
        assert!((items[0].end - 4.0).abs() < 1e-9);
        build_duration_budget(&mut items, 30.0);
        // 30 - 4（原声锁定时长）- 1.25（解说「他转身离开」5 字 / 4）= 24.75 全给画面行
        assert!((items[2].duration - 24.75).abs() < 1e-6, "{:?}", items[2]);
    }

    #[test]
    fn parse_matched_converges() {
        let items = vec![
            ScriptItem { kind: "narration".into(), text: "他笑了".into(), duration: 2.0, ..Default::default() },
            ScriptItem { kind: "srt".into(), text: "别走".into(), duration: 1.0, sta: 10.0, end: 11.0, locked: true },
        ];
        let reply = r#"[{"type":"narration","text":"他笑了","sta":1.0,"end":9.0},{"type":"srt","text":"别走","sta":0,"end":0}]"#;
        let out = parse_matched_script(reply, &items, "x.mp4", 100.0, 0.0, 100.0).unwrap();
        assert_eq!(out.len(), 2);
        assert!((out[0].end - out[0].sta - 2.0).abs() < 1e-6);
        assert!((out[1].sta - 10.0).abs() < 1e-9 && (out[1].end - 11.0).abs() < 1e-9);
    }

    #[test]
    fn similarity_threshold() {
        assert!(text_similarity("我们走吧", "我们走吧") == 1.0);
        assert!(text_similarity("我们今天走吧", "我们走吧") > 0.6);
        assert_eq!(normalize_for_match("你好，世界！"), "你好世界");
    }
}
