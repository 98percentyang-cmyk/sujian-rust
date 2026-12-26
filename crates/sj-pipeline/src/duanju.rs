//! 短剧/影视解说深度能力核心（逐函数对齐原版 `XinRuiSuJianAI.Views\DuanJuJieshuo.cs`）。
//!
//! 已移植的确定性逻辑（无 IO，可单测）：
//!   * `parse_scene_groups` / `clean_json` / `clean_json_object`            —— 原版 `ParseSceneGroups` / `CleanJson` / `CleanJsonObject`
//!   * `parse_time_seconds`                                                  —— 原版 `ParseTimeSeconds`（MM:SS / HH:MM:SS）
//!   * `split_event_text`                                                    —— 原版 `SplitEventText`（拆 `[人物]台词[画面:]描述`）
//!   * `build_scenes_from_groups`                                            —— 原版 `BuildScenesFromGroups`
//!   * `build_scenes_from_srt` / `find_group_at`                             —— 原版 `BuildScenesFromSrt` / `AddHua` / `FindGroupAt`
//!   * `parse_juqing` / `parse_kandian_list` / `format_kandian_list`         —— 原版 `AnalyzeScenesJuqingAsync` 解析部分
//!   * `build_compress_desc`                                                 —— 原版 `BuildCompressDesc`（压缩档位描述）
//!
//! 提示词原文：`prompts/duanju/DuanJuVideoFenxi.txt`、`DuanjuFenxiJuqing.txt`、`DuanjuRanjian.txt`、
//! `DuanjuXuanzeJingtou.txt`、`DuanjuSendWen.txt`、`DuanjuShenheWenan*.txt`、`DuanjuGouXueKaitou.txt`、
//! `DuanjuKaitouGaoguang.txt`（`crate::prompts` 中已暴露为常量）。

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// 原版 `DuanjuSceneGroupResult`：AI 返回的场景分组。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SceneGroupRaw {
    #[serde(default)]
    pub scene: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub start: String,
    #[serde(default)]
    pub end: String,
    #[serde(default)]
    pub events: Vec<EventRaw>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EventRaw {
    #[serde(default)]
    pub sta: String,
    #[serde(default)]
    pub end: String,
    #[serde(default, rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub text: String,
}

/// 原版 `DuanjuEventModel`（秒数已换算）
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct DuanjuEvent {
    pub sta: f64,
    pub end: f64,
    #[serde(rename = "type")]
    pub kind: String,
    pub text: String,
}

/// 原版 `DuanjuSceneGroupModel`
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SceneGroup {
    pub id: i32,
    #[serde(rename = "SceneName")]
    pub scene_name: String,
    #[serde(rename = "Description")]
    pub description: String,
    pub sta: f64,
    pub end: f64,
    #[serde(rename = "Events")]
    pub events: Vec<DuanjuEvent>,
}

/// 原版 `DuanjuSceneModel`（子片段/场景行）
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct DuanjuScene {
    pub id: i32,
    #[serde(rename = "GroupId")]
    pub group_id: i32,
    pub title: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub sta: f64,
    pub end: f64,
    pub text: String,
    pub hua: String,
}

/// 原版 `JuqingData`
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct JuqingData {
    pub fenxi_juqing: String,
    pub kandian_list: Vec<String>,
    pub kandian_data: String,
    pub jianjia_json: String,
    pub jiewei_text: String,
}

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

/// 原版 `CleanJson`：去 markdown 代码块包裹后截取首个 `[` 到末个 `]`。
pub fn clean_json(content: &str) -> String {
    let mut t = content.trim();
    if let Some(rest) = t.strip_prefix("```json") {
        t = rest;
    } else if let Some(rest) = t.strip_prefix("```") {
        t = rest;
    }
    if let Some(rest) = t.strip_suffix("```") {
        t = rest;
    }
    let t = t.trim();
    match (t.find('['), t.rfind(']')) {
        (Some(a), Some(b)) if b > a => t[a..=b].to_string(),
        _ => t.to_string(),
    }
}

/// 原版 `CleanJsonObject`：去 markdown 代码块包裹后截取首个 `{` 到末个 `}`。
pub fn clean_json_object(content: &str) -> String {
    let mut t = content.trim();
    if let Some(rest) = t.strip_prefix("```json") {
        t = rest;
    } else if let Some(rest) = t.strip_prefix("```") {
        t = rest;
    }
    if let Some(rest) = t.strip_suffix("```") {
        t = rest;
    }
    let t = t.trim();
    match (t.find('{'), t.rfind('}')) {
        (Some(a), Some(b)) if b > a => t[a..=b].to_string(),
        _ => t.to_string(),
    }
}

/// 原版 `ParseTimeSeconds`：`MM:SS`、`HH:MM:SS` 或纯秒；非法片段按 0 计。
pub fn parse_time_seconds(time: &str) -> f64 {
    let time = time.trim();
    if time.is_empty() {
        return 0.0;
    }
    let mut acc = 0.0;
    for part in time.split(':') {
        let v: f64 = part.trim().parse().unwrap_or(0.0);
        acc = acc * 60.0 + v;
    }
    acc
}

/// 原版 `JsonConvert.ToString` 语义：字符串取原文，其它取 JSON 文本。
fn json_text(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// 原版 `ParseKandianList`
pub fn parse_kandian_list(v: Option<&Value>) -> Vec<String> {
    let mut out = Vec::new();
    match v {
        None | Some(Value::Null) => {}
        Some(Value::Array(arr)) => {
            for it in arr {
                let s = json_text(it);
                if !s.trim().is_empty() {
                    out.push(s.trim().to_string());
                }
            }
        }
        Some(other) => {
            let s = json_text(other);
            if !s.trim().is_empty() {
                out.push(s.trim().to_string());
            }
        }
    }
    out
}

/// 原版 `FormatKandianList`：`1. xxx\n2. yyy`
pub fn format_kandian_list(list: &[String]) -> String {
    list.iter()
        .enumerate()
        .map(|(i, k)| format!("{}. {}", i + 1, k))
        .collect::<Vec<_>>()
        .join("\n")
}

/// 原版 `AnalyzeScenesJuqingAsync` 的响应解析（`fenxi_juqing`/`kandian_data`/`jianjia_json`/`jiewei_text`）。
pub fn parse_juqing(content: &str) -> Result<JuqingData, String> {
    let cleaned = clean_json_object(content);
    let v: Value = serde_json::from_str(&cleaned).map_err(|e| format!("剧情分析 JSON 解析失败: {e}"))?;
    let list = parse_kandian_list(v.get("kandian_data"));
    Ok(JuqingData {
        fenxi_juqing: json_text(v.get("fenxi_juqing").unwrap_or(&Value::Null)),
        kandian_data: format_kandian_list(&list),
        kandian_list: list,
        jianjia_json: json_text(v.get("jianjia_json").unwrap_or(&Value::Null)),
        jiewei_text: json_text(v.get("jiewei_text").unwrap_or(&Value::Null)),
    })
}

/// 原版 `ParseSceneGroups`：AI 返回 JSON 数组 → 场景分组（空/解析失败返回 None）。
pub fn parse_scene_groups(content: &str) -> Option<Vec<SceneGroup>> {
    let cleaned = clean_json(content);
    let list: Vec<SceneGroupRaw> = serde_json::from_str(&cleaned).ok()?;
    if list.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(list.len());
    for (i, item) in list.into_iter().enumerate() {
        let name = if item.scene.trim().is_empty() {
            "（未命名场景）".to_string()
        } else {
            item.scene.trim().to_string()
        };
        let desc = if item.description.trim().is_empty() {
            String::new()
        } else {
            item.description.trim().to_string()
        };
        let events = item
            .events
            .into_iter()
            .map(|e| DuanjuEvent {
                sta: parse_time_seconds(&e.sta),
                end: parse_time_seconds(&e.end),
                kind: e.kind,
                text: e.text,
            })
            .collect();
        out.push(SceneGroup {
            id: i as i32 + 1,
            scene_name: name,
            description: desc,
            sta: parse_time_seconds(&item.start),
            end: parse_time_seconds(&item.end),
            events,
        });
    }
    Some(out)
}

/// 原版 `SplitEventText`：拆 `[人物]台词[画面:]画面描述` → (台词, 画面描述)。
pub fn split_event_text(raw: &str) -> (String, String) {
    if raw.trim().is_empty() {
        return (String::new(), String::new());
    }
    let mut line_part = raw;
    let mut hua_desc = "";
    if let Some(pos) = raw.find("[画面") {
        line_part = &raw[..pos];
        hua_desc = &raw[pos..];
    }
    if !hua_desc.is_empty() {
        let mut t = hua_desc.trim();
        if let Some(rest) = t.strip_prefix("[画面") {
            t = rest;
            t = t.trim_start_matches([':', '：', ']', ' ', '\t']);
        }
        hua_desc = t.trim();
    }
    let mut t = line_part.trim();
    if t.starts_with('[') {
        if let Some(pos) = t.find(']') {
            t = t[pos + 1..].trim();
        }
    }
    (t.to_string(), hua_desc.to_string())
}

/// 原版 `BuildScenesFromGroups`
pub fn build_scenes_from_groups(groups: &[SceneGroup]) -> Vec<DuanjuScene> {
    let mut out = Vec::new();
    let mut id = 1;
    for g in groups {
        if g.events.is_empty() {
            out.push(DuanjuScene {
                id,
                group_id: g.id,
                title: g.scene_name.clone(),
                kind: "hua".into(),
                sta: g.sta,
                end: g.end,
                text: String::new(),
                hua: g.description.clone(),
            });
            id += 1;
            continue;
        }
        for ev in &g.events {
            if ev.sta < ev.end {
                let is_hua = ev.kind.eq_ignore_ascii_case("hua");
                let (line, hua_desc) = split_event_text(&ev.text);
                out.push(DuanjuScene {
                    id,
                    group_id: g.id,
                    title: g.scene_name.clone(),
                    kind: if is_hua { "hua".into() } else { "srt".into() },
                    sta: ev.sta,
                    end: ev.end,
                    text: if is_hua { String::new() } else { line },
                    hua: if hua_desc.trim().is_empty() { g.description.clone() } else { hua_desc },
                });
                id += 1;
            }
        }
    }
    out
}

/// 原版 `FindGroupAt`：命中区间 [sta,end] 直接返回，否则取端点最近的分组。
pub fn find_group_at(seconds: f64, groups: &[SceneGroup]) -> Option<&SceneGroup> {
    if groups.is_empty() {
        return None;
    }
    for g in groups {
        if seconds >= g.sta && seconds <= g.end {
            return Some(g);
        }
    }
    let mut best: Option<&SceneGroup> = None;
    let mut min = f64::MAX;
    for g in groups {
        let d = (seconds - g.sta).abs().min((seconds - g.end).abs());
        if d < min {
            min = d;
            best = Some(g);
        }
    }
    best
}

#[allow(clippy::too_many_arguments)]
fn add_hua(out: &mut Vec<DuanjuScene>, sta: f64, end: f64, g: Option<&SceneGroup>, id: &mut i32) {
    if end - sta < 0.01 {
        return;
    }
    out.push(DuanjuScene {
        id: *id,
        group_id: g.map(|x| x.id).unwrap_or(0),
        title: g.map(|x| x.scene_name.clone()).unwrap_or_default(),
        kind: "hua".into(),
        sta: round2(sta),
        end: round2(end),
        text: String::new(),
        hua: g.map(|x| x.description.clone()).unwrap_or_default(),
    });
    *id += 1;
}

/// 原版 `BuildScenesFromSrt` + `AddHua`：以识别出的字幕为骨架，空隙 ≥0.4s 补画面段。
pub fn build_scenes_from_srt(srt: &[(f64, f64, String)], groups: &[SceneGroup]) -> Vec<DuanjuScene> {
    let mut out = Vec::new();
    if srt.is_empty() {
        return out;
    }
    let mut items: Vec<&(f64, f64, String)> = srt.iter().collect();
    items.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut total_end = items.last().map(|x| x.1).unwrap_or(0.0);
    if let Some(mx) = groups.iter().map(|g| g.end).fold(None, |a: Option<f64>, x| Some(a.map_or(x, |v| v.max(x)))) {
        total_end = total_end.max(mx);
    }
    let mut id = 1;
    if items[0].0 >= 0.4 {
        add_hua(&mut out, 0.0, items[0].0, find_group_at(items[0].0 / 2.0, groups), &mut id);
    }
    for i in 0..items.len() {
        let (st, en, tx) = items[i];
        let g = find_group_at(*st, groups);
        out.push(DuanjuScene {
            id,
            group_id: g.map(|x| x.id).unwrap_or(0),
            title: g.map(|x| x.scene_name.clone()).unwrap_or_default(),
            kind: "srt".into(),
            sta: round2(*st),
            end: round2(*en),
            text: tx.clone(),
            hua: g.map(|x| x.description.clone()).unwrap_or_default(),
        });
        id += 1;
        if i + 1 < items.len() {
            let end_time = *en;
            let next_start = items[i + 1].0;
            if next_start - end_time >= 0.4 {
                add_hua(&mut out, end_time, next_start, find_group_at((end_time + next_start) / 2.0, groups), &mut id);
            }
        } else if total_end - *en >= 0.4 {
            add_hua(&mut out, *en, total_end, find_group_at(total_end - 0.01, groups), &mut id);
        }
    }
    out
}

/// 原版 `BuildCompressDesc`：压缩档位描述（供 `DuanjuXuanzeJingtou` 提示词使用）。
pub fn build_compress_desc(mode: &str) -> &'static str {
    match mode {
        "auto" => "自动精简剧情：由你判断保留量，通常应保留约50%~60%的剧情内容（keep_ids 数量约为输入子片段总数的50%~60%），从核心冲突点切入，跳过铺垫性前因与冗余支线，只保留主线冲突推进与关键高光；以完整台词为单位取舍，绝不从一句话中间切断，也绝不允许把全部子片段都保留。",
        "30" | "to30" => "精简到约30%：只保留最核心的剧情骨架与关键冲突，删减冗余对话、支线与过渡；以完整台词为单位取舍，绝不从一句话中间切断。",
        "50" | "to50" => "精简到约50%：保留核心剧情与重要细节，删减冗余与次要支线；以完整台词为单位取舍，绝不从一句话中间切断。",
        "80" | "to80" => "精简到约80%：适当删减冗余与过渡片段，保留绝大部分剧情；以完整台词为单位取舍，绝不从一句话中间切断。",
        "retell" => "自动重述剧情：对正片画面进行重述式重排，可删除冗余支线、铺垫与拖节奏片段，也可打乱画面顺序（把最高能、最能钩住观众的片段前置，再按因果/情绪重排）。重排后的片段直接连播时（暂无解说），整个剧情节奏必须完整、流畅、连贯，让观众不依赖解说也能看懂前因后果。硬性约束：1. 每个子片段 id 只能出现一次，绝不重复保留同一个画面；2. 以完整台词为单位取舍，绝不从一句话中间切断，对话不能断；3. 不得东一个画面、西一个画面地乱跳，相邻保留片段之间必须有时间或因果衔接，直接播放原片要连续。",
        _ => "不精简：保留全部片段。",
    }
}

/// 原版 `AnalyzeScenesJuqingAsync` 的输入：场景数组 JSON（`[{id,title,type,sta,end,text,hua}]`）。
pub fn scenes_input_json(scenes: &[DuanjuScene]) -> String {
    serde_json::to_string(scenes).unwrap_or_else(|_| "[]".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_and_clean_json() {
        assert_eq!(parse_time_seconds("01:23"), 83.0);
        assert_eq!(parse_time_seconds("1:02:03"), 3723.0);
        assert_eq!(parse_time_seconds("12.5"), 12.5);
        assert_eq!(clean_json("```json\n[{\"a\":1}]\n```"), "[{\"a\":1}]");
        assert_eq!(clean_json_object("先说两句 {\"x\":1} 结束"), "{\"x\":1}");
    }

    #[test]
    fn split_event_text_matches_original() {
        let (line, hua) = split_event_text("[张猛]你再唱[画面:]张猛攥紧拳头，神情愤怒");
        assert_eq!(line, "你再唱");
        assert_eq!(hua, "张猛攥紧拳头，神情愤怒");
        let (line, hua) = split_event_text("[画面:]一个男人护住小女孩");
        assert_eq!(line, "");
        assert_eq!(hua, "一个男人护住小女孩");
    }

    #[test]
    fn parse_groups_and_build_scenes() {
        let raw = r#"```json
        [{"scene":"餐厅","description":"灯光昏暗","start":"00:01","end":"00:10","events":[
          {"sta":"00:01","end":"00:04","type":"srt","text":"[李娜]你回来了[画面:]李娜推门"},
          {"sta":"00:04","end":"00:06","type":"hua","text":"[画面:]镜头特写项链"},
          {"sta":"00:05","end":"00:05","type":"srt","text":"无效事件"}
        ]}]
        ```"#;
        let groups = parse_scene_groups(raw).unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].scene_name, "餐厅");
        let scenes = build_scenes_from_groups(&groups);
        assert_eq!(scenes.len(), 2);
        assert_eq!(scenes[0].kind, "srt");
        assert_eq!(scenes[0].text, "你回来了");
        assert_eq!(scenes[0].hua, "李娜推门");
        assert_eq!(scenes[1].kind, "hua");
        assert_eq!(scenes[1].text, "");
        assert_eq!(scenes[1].hua, "镜头特写项链");
    }

    #[test]
    fn srt_scenes_fill_hua_gaps() {
        let groups = vec![SceneGroup {
            id: 1,
            scene_name: "客厅".into(),
            description: "客厅".into(),
            sta: 0.0,
            end: 10.0,
            events: vec![],
        }];
        let srt = vec![(1.0, 3.0, "你好".to_string()), (5.0, 9.0, "再见".to_string())];
        let scenes = build_scenes_from_srt(&srt, &groups);
        // 0-1 前置画面 + 1-3 字幕 + 3-5 间隙画面 + 5-9 字幕 + 9-10 尾画面
        assert_eq!(scenes.len(), 5);
        assert_eq!(scenes[0].kind, "hua");
        assert_eq!((scenes[0].sta, scenes[0].end), (0.0, 1.0));
        assert_eq!(scenes[1].kind, "srt");
        assert_eq!(scenes[2].kind, "hua");
        assert_eq!((scenes[2].sta, scenes[2].end), (3.0, 5.0));
        assert_eq!(scenes[4].kind, "hua");
        assert_eq!((scenes[4].sta, scenes[4].end), (9.0, 10.0));
        assert!(scenes.iter().all(|s| s.group_id == 1));
        assert!(scenes.iter().all(|s| s.title == "客厅"));
    }

    #[test]
    fn parse_juqing_fields() {
        let raw = "```json\n{\"fenxi_juqing\":\"完整剧情\",\"kandian_data\":[\"高光1\",\"高光2\",\"高光3\"],\"jianjia_json\":\"剪辑顺序\",\"jiewei_text\":\"看全集\"}\n```";
        let j = parse_juqing(raw).unwrap();
        assert_eq!(j.fenxi_juqing, "完整剧情");
        assert_eq!(j.kandian_list.len(), 3);
        assert_eq!(j.kandian_data, "1. 高光1\n2. 高光2\n3. 高光3");
        assert_eq!(j.jianjia_json, "剪辑顺序");
        assert_eq!(j.jiewei_text, "看全集");
    }
}
// ──────────────────────────── 异步阶段（对照原版 ParseVideoAsync / AnalyzeScenesJuqingAsync）────────────────────────────

async fn llm_text(cfg: &sj_core::Config, model: &str, system: &str, user: String, temperature: f32) -> Result<String, String> {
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

/// 原版 `ParseVideoAsync` 的 AI 部分：可选拼接识别字幕 → 多模态识别视频 → `ParseSceneGroups`。
pub async fn recognize_scene_groups(
    model_code: &str,
    api_key: &str,
    video: &Path,
    srt_text: Option<&str>,
) -> anyhow::Result<Vec<SceneGroup>> {
    let mut prompt = crate::prompts::DUANJU_VIDEO_FENXI.to_string();
    if let Some(s) = srt_text {
        if !s.trim().is_empty() {
            prompt.push_str("\n\n【识别字幕（SRT）】\n");
            prompt.push_str(s);
        }
    }
    let content = sj_ai::fenxi_video_file(model_code, api_key, video, &prompt).await?;
    let groups = parse_scene_groups(&content).ok_or_else(|| anyhow::anyhow!("视频识别结果解析失败。"))?;
    Ok(groups)
}

/// 原版 `AnalyzeScenesJuqingAsync`：场景 JSON + `DuanjuFenxiJuqing` 提示词 → 解析剧情分析。
pub async fn analyze_juqing_llm(cfg: &sj_core::Config, model: &str, scenes: &[DuanjuScene]) -> Result<JuqingData, String> {
    if scenes.is_empty() {
        return Ok(JuqingData::default());
    }
    let user = format!(
        "{}\n【场景数据（JSON）】\n{}",
        crate::prompts::DUANJU_FENXI_JUQING,
        scenes_input_json(scenes)
    );
    let raw = llm_text(cfg, model, "你是一名资深短剧内容分析师，只输出 JSON。", user, 0.3).await?;
    parse_juqing(&raw)
}

// ──────────────────────────── 选镜头 / 解说文案 / 开头生成（对照 DuanJuJieshuo.cs L1877-2355）────────────────────────────

/// 原版 `Config.PipeiListModel`（短剧合成脚本条目）
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct PipeiItem {
    pub id: i32,
    #[serde(rename = "type")]
    pub kind: String,
    pub text: String,
    #[serde(default)]
    pub org: String,
    #[serde(default)]
    pub video_path: String,
    #[serde(default)]
    pub cover_path: String,
    pub sta: f64,
    pub end: f64,
    pub duration: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct KeptScenesResult {
    pub kept_scenes: Vec<DuanjuScene>,
    pub jiewei_id: i32,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct XuanzeResult {
    #[serde(default)]
    keep_ids: Vec<i32>,
    #[serde(default)]
    #[allow(dead_code)]
    jieshuo_ids: Vec<i32>,
    #[serde(default)]
    jiewei_id: i32,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct SendWenResult {
    #[serde(default)]
    pub id: i32,
    #[serde(default)]
    pub text: String,
}

/// 原版 `SelectNarrationIds`：剔除结尾定格段后按比例从首尾均匀挑解说段。
pub fn select_narration_ids(kept: &[DuanjuScene], ratio_value: f64, jiewei_id: i32) -> Vec<i32> {
    let list: Vec<&DuanjuScene> = kept.iter().filter(|s| s.id != jiewei_id).collect();
    let count = list.len() as i32;
    if count <= 0 {
        return vec![];
    }
    let num = (count as f64 * ratio_value).round() as i32;
    if num <= 0 {
        return vec![];
    }
    if num >= count {
        return list.iter().map(|s| s.id).collect();
    }
    let num2 = (num + 1) / 2;
    let num3 = num - num2;
    let num4 = count - num;
    let num5 = num4 / 3;
    let num6 = num4 / 3;
    let mut out = Vec::new();
    let mut idx = num5;
    for _ in 0..num2 {
        if (idx as usize) < list.len() {
            out.push(list[idx as usize].id);
        }
        idx += 1;
    }
    idx += num6;
    for _ in 0..num3 {
        if (idx as usize) < list.len() {
            out.push(list[idx as usize].id);
        }
        idx += 1;
    }
    out
}

fn scenes_prompt_json(scenes: &[DuanjuScene]) -> String {
    let arr: Vec<serde_json::Value> = scenes
        .iter()
        .map(|s| {
            serde_json::json!({
                "id": s.id,
                "title": s.title,
                "type": s.kind,
                "sta": s.sta,
                "end": s.end,
                "text": s.text,
                "hua": s.hua,
            })
        })
        .collect();
    serde_json::to_string(&arr).unwrap_or_else(|_| "[]".into())
}

/// "不精简" / "none" 归为 None 档
fn yasuo_is_none(mode: &str) -> bool {
    matches!(mode.trim(), "" | "none" | "不精简")
}

/// 原版 `SelectKeptScenesAsync`：`DuanjuXuanzeJingtou` → (保留片段列表, 结尾定格 id)。
pub async fn select_kept_scenes_llm(
    cfg: &sj_core::Config,
    model: &str,
    scenes: &[DuanjuScene],
    juqing: &JuqingData,
    kaitou_wenan: &str,
    yasuo_mode: &str,
    think: bool,
) -> Result<KeptScenesResult, String> {
    let mut full = format!(
        "{}\n\n【子片段列表（JSON）】\n{}\n\n【开头文案】\n{}\n\n【衔接方式】\n跟着开头片段往后继续走\n\n【压缩程度】\n{}\n\n【挑片约束】\n挑选原则（压缩剧情，不是压缩画面）：\n1. 以完整台词为单位挑选：子片段里 type 为 srt 的是台词片段，其 text 就是说话/台词内容，绝不能从一句话中间切断；半句台词要么整体保留、要么整体删除。\n2. 剧情连贯：相邻保留片段之间要保持时间顺序或因果衔接，避免东跳西跳、让观众看不懂。\n\n【高光时刻】\n{}\n\n【剪辑大纲】\n{}",
        crate::prompts::DUANJU_XUANZE_JINGTOU,
        scenes_prompt_json(scenes),
        kaitou_wenan,
        build_compress_desc(yasuo_mode),
        juqing.kandian_data,
        juqing.jianjia_json
    );
    if think {
        // 原版「压缩剧情是否开启思考模式」= 开启：先在心里排完整条片，再挑片
        full.push_str(
            "\n\n【思考模式】\n开启：先在脑内把整集从开头到结尾过一遍，理清主线人物与关键反转，再决定保留/删除哪些子片段。\n判断标准按优先级：① 保住完整台词（一句话不切断）② 保住因果衔接（前因后果都在）③ 删掉重复铺垫与无关支线。\n宁可多留一点，也不要让剧情断句、跳戏；思考过程不要输出，只输出 JSON。",
        );
    }
    let raw = llm_text(cfg, model, "你是一名短剧剪辑策划，只输出 JSON。", full, 0.3).await?;
    let parsed: Option<XuanzeResult> = serde_json::from_str(&clean_json_object(&raw)).ok();
    if yasuo_is_none(yasuo_mode) {
        return Ok(KeptScenesResult {
            kept_scenes: scenes.to_vec(),
            jiewei_id: parsed.map(|x| x.jiewei_id).unwrap_or(0),
        });
    }
    let xz = match parsed {
        Some(x) if !x.keep_ids.is_empty() => x,
        _ => return Err("选镜头结果解析失败。".into()),
    };
    let mut kept = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for id in &xz.keep_ids {
        if seen.insert(*id) {
            if let Some(s) = scenes.iter().find(|s| s.id == *id) {
                kept.push(s.clone());
            }
        }
    }
    if kept.is_empty() {
        return Err("正片保留片段为空，请检查子片段列表。".into());
    }
    Ok(KeptScenesResult { kept_scenes: kept, jiewei_id: xz.jiewei_id })
}

fn default_jieshuo_requirement() -> &'static str {
    "用大白话讲，别端着。根据当前画面正在发生的事，快速把剧情往下拉片介绍：谁在干什么、接下来要出什么事、有什么看点。不要一句句复述画面里观众自己能看懂的内容；重点是补信息、带情绪、勾着观众往下看。语气像给朋友讲短剧，短平快，有钩子。"
}

/// 原版 `GenerateZhengpianAsync`：选镜头 → 挑解说 → 写解说 → 字数审稿重写 → 组装 `PipeiItem`（结尾定格段替换为结束语解说）。
#[allow(clippy::too_many_arguments)]
pub async fn generate_zhengpian_llm(
    cfg: &sj_core::Config,
    model: &str,
    video_path: &str,
    scenes: &[DuanjuScene],
    juqing: &JuqingData,
    kaitou_wenan: &str,
    ratio_percent: i32,
    yasuo_mode: &str,
    yasuo_think: bool,
    lang_name: &str,
    jieshuo_req: Option<&str>,
) -> Result<Vec<PipeiItem>, String> {
    if scenes.is_empty() {
        return Err("当前没有可用的子片段。".into());
    }
    let ratio_value = ratio_percent as f64 / 100.0;
    let sel = select_kept_scenes_llm(cfg, model, scenes, juqing, kaitou_wenan, yasuo_mode, yasuo_think).await?;
    let kept = sel.kept_scenes;
    let jiewei_text = juqing.jiewei_text.trim().to_string();
    let jiewei_id = if jiewei_text.is_empty() { 0 } else { sel.jiewei_id };
    let jieshuo_ids = select_narration_ids(&kept, ratio_value, jiewei_id);
    let mut ai_dict: std::collections::HashMap<i32, String> = std::collections::HashMap::new();
    if !jieshuo_ids.is_empty() {
        let selected: Vec<&DuanjuScene> = kept.iter().filter(|s| jieshuo_ids.contains(&s.id)).collect();
        if selected.is_empty() {
            return Err("挑选的解说子片段不存在于正片保留片段数据。".into());
        }
        let arr: Vec<serde_json::Value> = selected
            .iter()
            .map(|s| {
                serde_json::json!({
                    "id": s.id,
                    "title": s.title,
                    "type": s.kind,
                    "text_quantity": ((s.end - s.sta) * 4.0).round().max(10.0) as i64,
                    "duration": round2(s.end - s.sta),
                    "text": s.text,
                    "hua": s.hua,
                })
            })
            .collect();
        let selected_json = serde_json::to_string(&arr).unwrap_or_else(|_| "[]".into());
        let req = jieshuo_req.map(|x| x.trim()).filter(|x| !x.is_empty()).unwrap_or_else(|| default_jieshuo_requirement());
        let send_wen_full = format!(
            "{}\n\n【待处理子片段列表（JSON）】\n{}\n\n【完整剧情】\n{}\n\n【高光时刻】\n{}\n\n【剪辑大纲】\n{}\n\n【开头文案】\n{}\n\n【衔接方式】\n跟着开头片段往后继续走\n\n【解说比例】\n{}%\n\n【解说要求】\n{}\n\n【输出语言】\n{}",
            crate::prompts::DUANJU_SEND_WEN,
            selected_json,
            juqing.fenxi_juqing,
            juqing.kandian_data,
            juqing.jianjia_json,
            kaitou_wenan,
            ratio_percent,
            req,
            lang_name
        );
        let raw = llm_text(cfg, model, "你是一名短剧解说脚本编剧，只输出 JSON 数组。", send_wen_full, 0.3).await?;
        let results: Vec<SendWenResult> = serde_json::from_str(&clean_json(&raw)).map_err(|e| format!("解说文案生成结果解析失败: {e}"))?;
        if results.is_empty() {
            return Err("解说文案生成结果解析失败。".into());
        }
        for r in results {
            let t = r.text.trim();
            if !t.is_empty() {
                ai_dict.entry(r.id).or_insert_with(|| t.to_string());
            }
        }
    }
    if !ai_dict.is_empty() {
        let mut problematic: Vec<serde_json::Value> = Vec::new();
        for (id, text) in &ai_dict {
            let scene = match kept.iter().find(|s| s.id == *id) {
                Some(s) => s,
                None => continue,
            };
            let duration = scene.end - scene.sta;
            if duration <= 0.0 {
                continue;
            }
            let dub_duration = text.chars().count() as f64 / 4.0;
            let speed_ratio = dub_duration / duration;
            if !(0.8..=1.2).contains(&speed_ratio) {
                let min_q = (duration * 4.0 * 0.8).round() as i64;
                let mut max_q = (duration * 4.0 * 1.2).round() as i64;
                if max_q < min_q {
                    max_q = min_q;
                }
                problematic.push(serde_json::json!({
                    "id": scene.id,
                    "title": scene.title,
                    "type": scene.kind,
                    "text": scene.text,
                    "hua": scene.hua,
                    "current_text": text,
                    "current_quantity": text.chars().count() as i64,
                    "min_quantity": min_q,
                    "max_quantity": max_q,
                    "duration": round2(duration),
                }));
            }
        }
        if !problematic.is_empty() {
            let pjson = serde_json::to_string(&problematic).unwrap_or_else(|_| "[]".into());
            let shenhe_full = format!(
                "{}\n\n【待重写解说片段列表（JSON）】\n{}\n\n【完整剧情】\n{}\n\n【高光时刻】\n{}\n\n【剪辑大纲】\n{}\n\n【开头文案】\n{}\n\n【输出语言】\n{}",
                crate::prompts::DUANJU_SHENHE_WENAN,
                pjson,
                juqing.fenxi_juqing,
                juqing.kandian_data,
                juqing.jianjia_json,
                kaitou_wenan,
                lang_name
            );
            let raw = llm_text(cfg, model, "你是一名短剧解说文案审核员，只输出 JSON 数组。", shenhe_full, 0.3).await?;
            if let Ok(results) = serde_json::from_str::<Vec<SendWenResult>>(&clean_json(&raw)) {
                for r in results {
                    let t = r.text.trim();
                    if !t.is_empty() && ai_dict.contains_key(&r.id) {
                        ai_dict.insert(r.id, t.to_string());
                    }
                }
            }
        }
    }
    let mut result: Vec<PipeiItem> = Vec::new();
    let mut sort = 1;
    for s in &kept {
        if jiewei_id <= 0 || s.id != jiewei_id || jiewei_text.is_empty() {
            let (kind, text) = if let Some(ai_text) = ai_dict.get(&s.id) {
                ("narration".to_string(), ai_text.clone())
            } else if s.kind == "srt" {
                ("srt".to_string(), s.text.trim().to_string())
            } else {
                ("hua".to_string(), String::new())
            };
            if kind != "hua" || !text.trim().is_empty() {
                result.push(PipeiItem {
                    id: sort,
                    kind,
                    text,
                    org: String::new(),
                    video_path: video_path.to_string(),
                    cover_path: String::new(),
                    sta: round2(s.sta),
                    end: round2(s.end),
                    duration: round2(s.end - s.sta),
                });
                sort += 1;
            }
        }
    }
    if !jiewei_text.is_empty() && jiewei_id > 0 {
        if let Some(jw) = kept.iter().find(|s| s.id == jiewei_id).or_else(|| kept.last()) {
            result.push(PipeiItem {
                id: sort,
                kind: "narration".into(),
                text: jiewei_text,
                org: String::new(),
                video_path: video_path.to_string(),
                cover_path: String::new(),
                sta: round2(jw.sta),
                end: round2(jw.end),
                duration: round2(jw.end - jw.sta),
            });
        }
    }
    if result.is_empty() {
        return Err("AI生成失败：所有文案内容均为空，请重试。".into());
    }
    Ok(result)
}

/// 原版 `BuildPlainZhengpianAsync`：不做解说（只选片或全保留），原片对话/画面直接组装。
pub async fn build_plain_zhengpian_llm(
    cfg: &sj_core::Config,
    model: &str,
    video_path: &str,
    scenes: &[DuanjuScene],
    juqing: &JuqingData,
    kaitou_wenan: &str,
    yasuo_mode: &str,
    think: bool,
) -> Result<Vec<PipeiItem>, String> {
    if scenes.is_empty() {
        return Ok(Vec::new());
    }
    let kept = if yasuo_is_none(yasuo_mode) {
        scenes.to_vec()
    } else {
        select_kept_scenes_llm(cfg, model, scenes, juqing, kaitou_wenan, yasuo_mode, think).await?.kept_scenes
    };
    let mut out = Vec::new();
    let mut sort = 1;
    for s in &kept {
        let (kind, text) = if s.kind == "srt" { ("srt".to_string(), s.text.trim().to_string()) } else { ("hua".to_string(), String::new()) };
        if kind == "srt" && text.is_empty() {
            continue;
        }
        out.push(PipeiItem {
            id: sort,
            kind,
            text,
            org: String::new(),
            video_path: video_path.to_string(),
            cover_path: String::new(),
            sta: round2(s.sta),
            end: round2(s.end),
            duration: round2(s.end - s.sta),
        });
        sort += 1;
    }
    Ok(out)
}

/// 原版 `DogbloodMaterial`（本地狗血开头素材：目录名=category，文件名 `时长_画面描述.mp4`）
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DogbloodMaterial {
    pub video_id: i32,
    pub video_path: String,
    pub duration: f64,
    pub content: String,
    pub category: String,
}

/// 原版 `LoadDogbloodMaterials`：`<data>/DuanjuGouxue/<category>/<dur>_<content>.mp4`。
pub fn load_dogblood_materials(dir: &Path) -> Vec<DogbloodMaterial> {
    let mut list = Vec::new();
    if !dir.is_dir() {
        return list;
    }
    let mut dirs: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    let mut num = 1;
    for d in dirs {
        let category = d.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
        let mut files: Vec<_> = std::fs::read_dir(&d)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().map(|x| x.to_string_lossy().eq_ignore_ascii_case("mp4")).unwrap_or(false))
            .collect();
        files.sort();
        for f in files {
            let stem = f.file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
            let (dur, content) = match stem.find('_') {
                Some(pos) if pos > 0 => (stem[..pos].parse::<f64>().unwrap_or(0.0), stem[pos + 1..].to_string()),
                _ => (stem.parse::<f64>().unwrap_or(0.0), stem.clone()),
            };
            list.push(DogbloodMaterial {
                video_id: num,
                video_path: f.to_string_lossy().to_string(),
                duration: dur,
                content,
                category: category.clone(),
            });
            num += 1;
        }
    }
    list
}

#[derive(Debug, Clone, Default, Deserialize)]
struct GouxueAiItem {
    #[serde(default)]
    video_id: i32,
    #[serde(default)]
    text: String,
}

/// 原版 `GenerateGouxueKaitouAsync`：从本地狗血素材库随机挑 4~8 条画面 → `DuanjuGouXueKaitou` → 组装开头段。
/// `pick_index` 替代原版 `new Random().Next(4, 9)`（0..5 映射到 4..=8），`gaoguang_idx` 替代原版随机选前 3 条高光之一。
pub async fn generate_gouxue_kaitou_llm(
    cfg: &sj_core::Config,
    model: &str,
    juqing: &JuqingData,
    materials: &[DogbloodMaterial],
    pick_index: usize,
    gaoguang_idx: usize,
) -> Result<Vec<PipeiItem>, String> {
    if materials.is_empty() {
        return Err("未找到本地狗血开头素材库，请先根据教程下载素材到本地。".into());
    }
    let top = juqing.kandian_list.len().min(3);
    let target = if top == 0 { String::new() } else { juqing.kandian_list[gaoguang_idx % top].clone() };
    if target.trim().is_empty() {
        return Err("当前片段没有高光时刻，无法生成狗血开头。".into());
    }
    let segment_count = 4 + (pick_index % 5);
    let arr: Vec<serde_json::Value> = materials
        .iter()
        .map(|m| serde_json::json!({"video_id": m.video_id, "category": m.category, "content": m.content}))
        .collect();
    let materials_json = serde_json::to_string(&arr).unwrap_or_else(|_| "[]".into());
    let full = format!(
        "{}\n<输入数据1>目标高光时刻：\n{}\n\n<输入数据2>画面素材库：\n{}\n\n<输入数据3>画面数量：\n{}",
        crate::prompts::DUANJU_GOUXUE_KAITOU,
        target,
        materials_json,
        segment_count
    );
    let raw = llm_text(cfg, model, "你是一名爆款短剧开头编剧，只输出 JSON 数组。", full, 0.9).await?;
    let items: Vec<GouxueAiItem> = serde_json::from_str(&clean_json(&raw)).map_err(|e| format!("狗血开头生成结果解析失败: {e}"))?;
    if items.is_empty() {
        return Err("狗血开头生成结果解析失败。".into());
    }
    let mut result = Vec::new();
    for (i, ai) in items.iter().enumerate() {
        let mat = materials.iter().find(|m| m.video_id == ai.video_id);
        let mat_path = mat.map(|m| m.video_path.clone()).unwrap_or_default();
        let video_dur = mat.map(|m| m.duration).unwrap_or(0.0);
        let text = ai.text.clone();
        let mut text_dur = text.chars().count() as f64 / 4.0;
        if text_dur < 1.0 {
            text_dur = 1.0;
        }
        let mut sta = if video_dur > text_dur { (video_dur - text_dur) / 2.0 } else { 0.0 };
        if sta < 0.0 {
            sta = 0.0;
        }
        let mut end = sta + text_dur;
        if video_dur > 0.0 && end > video_dur {
            end = video_dur;
        }
        result.push(PipeiItem {
            id: i as i32 + 1,
            kind: "narration".into(),
            text,
            org: mat.map(|m| m.content.clone()).unwrap_or_default(),
            video_path: mat_path,
            cover_path: String::new(),
            sta: round2(sta),
            end: round2(end),
            duration: round2(text_dur),
        });
    }
    Ok(result)
}

#[derive(Debug, Clone, Default, Deserialize)]
struct KaitouGaoguangAi {
    #[serde(default)]
    sort: i32,
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default)]
    sta: f64,
    #[serde(default)]
    end: f64,
    #[serde(default)]
    text: String,
}

/// 原版 `GenerateYuanpianKaitouAsync`：镜头信息 + 高光信息 → `DuanjuKaitouGaoguang`（默认「高光纯播放 / 15s」）。
pub async fn generate_yuanpian_kaitou_llm(
    cfg: &sj_core::Config,
    model: &str,
    video_path: &str,
    scenes: &[DuanjuScene],
    juqing: &JuqingData,
    lang_name: &str,
) -> Result<Vec<PipeiItem>, String> {
    let jingtou: Vec<serde_json::Value> = scenes
        .iter()
        .map(|s| serde_json::json!({"id": s.id, "sta": s.sta, "end": s.end, "text": s.text}))
        .collect();
    let jingtou_json = serde_json::to_string(&jingtou).unwrap_or_else(|_| "[]".into());
    let gaoguang_json = serde_json::json!({
        "fenxi_juqing": juqing.fenxi_juqing,
        "kandian_data": juqing.kandian_data,
        "jianjia_json": juqing.jianjia_json,
    })
    .to_string();
    let full = format!(
        "{}\n\n【镜头信息（JSON）】\n{}\n\n【高光信息（JSON）】\n{}\n\n【开头方式】\n高光纯播放\n\n【开头时长】\n15\n\n【用户要求】\n（空）\n\n【解说语言】\n{}",
        crate::prompts::DUANJU_KAITOU_GAOGUANG,
        jingtou_json,
        gaoguang_json,
        lang_name
    );
    let raw = llm_text(cfg, model, "你是一名短剧原片高光开头剪辑策划，只输出 JSON 数组。", full, 0.3).await?;
    let mut items: Vec<KaitouGaoguangAi> = serde_json::from_str(&clean_json(&raw)).map_err(|e| format!("原片高光开头生成结果解析失败: {e}"))?;
    if items.is_empty() {
        return Err("原片高光开头生成结果解析失败。".into());
    }
    items.sort_by_key(|x| x.sort);
    let mut result = Vec::new();
    for (i, it) in items.iter().enumerate() {
        let kind = match it.kind.as_str() {
            "narration" | "srt" | "hua" => it.kind.clone(),
            _ => "hua".to_string(),
        };
        result.push(PipeiItem {
            id: i as i32 + 1,
            kind,
            text: it.text.clone(),
            org: String::new(),
            video_path: video_path.to_string(),
            cover_path: String::new(),
            sta: round2(it.sta),
            end: round2(it.end),
            duration: round2(it.end - it.sta),
        });
    }
    Ok(result)
}

#[cfg(test)]
mod stage_tests {
    use super::*;

    fn sc(id: i32) -> DuanjuScene {
        DuanjuScene { id, kind: "srt".into(), sta: id as f64, end: id as f64 + 1.0, ..Default::default() }
    }

    #[test]
    fn narration_ids_match_original_spread() {
        let kept: Vec<DuanjuScene> = (1..=5).map(sc).collect();
        // count=5, ratio=0.4 -> num=2, num2=1, num3=1, num4=3, num5=1 -> 取 list[1], list[3]
        assert_eq!(select_narration_ids(&kept, 0.4, 0), vec![2, 4]);
        // 结束定格段不参与：剔除 id=5 后 count=4, ratio=0.5 -> num=2, num4=2, num5=0, num6=0 -> list[0], list[1]
        assert_eq!(select_narration_ids(&kept, 0.5, 5), vec![1, 2]);
        assert!(select_narration_ids(&kept, 0.0, 0).is_empty());
        assert_eq!(select_narration_ids(&kept, 1.0, 0), vec![1, 2, 3, 4, 5]);
    }

    #[test]
    fn compress_desc_modes() {
        assert!(build_compress_desc("none").contains("不精简"));
        assert!(build_compress_desc("30").contains("约30%"));
        assert!(build_compress_desc("retell").contains("重述剧情"));
    }
}

// ──────────────────────────── 短剧管线总编排（对照 DuanJuJieshuo.cs GenerateAllAsync L1510-1589）────────────────────────────

#[derive(Debug, Clone)]
pub struct DuanjuOptions {
    /// 视频多模态识别模型（空则 `qwen3.8-max-econ`）
    pub video_model: String,
    /// 普通 LLM 槽位模型（SendWen / 选镜头 / 开头等）
    pub llm_model: String,
    /// 先识别好的字幕（可选；存在时用它补画面段，并拼进识别提示词）
    pub srt_items: Option<Vec<(f64, f64, String)>>,
    /// 开头：None / Some("gouxue") / Some("yuanpian")
    pub kaitou_mode: Option<String>,
    pub need_jieshuo: bool,
    /// 解说比例百分比
    pub ratio_percent: i32,
    /// 压缩程度：none/auto/30/50/80/retell
    pub yasuo_mode: String,
    /// 原版「压缩剧情是否开启思考模式」：开启后挑片提示词走深度思考（挑片更连贯、更少切断台词）
    pub yasuo_think: bool,
    pub lang_name: String,
    /// 结尾成片（可选：追加一个 hua 段）
    pub jiewei_video: Option<(String, f64)>,
    pub jieshuo_req: Option<String>,
    pub gouxue_dir: Option<std::path::PathBuf>,
    /// 狗血开头随机参数（原版 Random: 画面条数 4..=8、目标高光前 3 取 1）
    pub rand_pick: usize,
    pub rand_gaoguang: usize,
}

impl Default for DuanjuOptions {
    fn default() -> Self {
        Self {
            video_model: String::new(),
            llm_model: String::new(),
            srt_items: None,
            kaitou_mode: None,
            need_jieshuo: true,
            ratio_percent: 80,
            yasuo_mode: "auto".into(),
            yasuo_think: false,
            lang_name: "中文".into(),
            jiewei_video: None,
            jieshuo_req: None,
            gouxue_dir: None,
            rand_pick: 0,
            rand_gaoguang: 0,
        }
    }
}

fn srt_text_of(items: &[(f64, f64, String)]) -> String {
    items
        .iter()
        .map(|(a, b, t)| format!("{} --> {}\n{}", fmt_srt_time(*a), fmt_srt_time(*b), t))
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn fmt_srt_time(sec: f64) -> String {
    let ms = (sec.max(0.0) * 1000.0).round() as u64;
    format!("{:02}:{:02}:{:02},{:03}", ms / 3_600_000, (ms / 60_000) % 60, (ms / 1000) % 60, ms % 1000)
}

/// 原版 `GenerateAllAsync`：识别场景 → 剧情分析 → 开头（狗血/原片高光）→ 正片（解说/纯片）→ 合并结尾成片 → 重新编号。
pub async fn run_generate_all(
    cfg: &sj_core::Config,
    video_path: &str,
    api_key: &str,
    opt: &DuanjuOptions,
) -> Result<Vec<PipeiItem>, String> {
    let srt_text = opt.srt_items.as_ref().filter(|v| !v.is_empty()).map(|v| srt_text_of(v));
    let groups = recognize_scene_groups(&opt.video_model, api_key, Path::new(video_path), srt_text.as_deref())
        .await
        .map_err(|e| format!("{e:#}"))?;
    let scenes = match opt.srt_items.as_ref() {
        Some(items) if !items.is_empty() => build_scenes_from_srt(items, &groups),
        _ => build_scenes_from_groups(&groups),
    };
    let juqing = analyze_juqing_llm(cfg, &opt.video_model, &scenes).await?;
    let mut kaitou_items: Vec<PipeiItem> = Vec::new();
    match opt.kaitou_mode.as_deref().map(|s| s.trim()) {
        Some("gouxue") | Some("狗血") => {
            let dir = opt.gouxue_dir.clone().unwrap_or_else(|| sj_core::data_dir().join("DuanjuGouxue"));
            let mats = load_dogblood_materials(&dir);
            kaitou_items = generate_gouxue_kaitou_llm(cfg, &opt.llm_model, &juqing, &mats, opt.rand_pick, opt.rand_gaoguang).await?;
        }
        Some("yuanpian") | Some("原片素材") => {
            kaitou_items = generate_yuanpian_kaitou_llm(cfg, &opt.llm_model, video_path, &scenes, &juqing, &opt.lang_name).await?;
        }
        _ => {}
    }
    let kaitou_wenan: String = kaitou_items
        .iter()
        .map(|i| i.text.trim())
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join("");
    let zhengpian = if opt.need_jieshuo {
        generate_zhengpian_llm(
            cfg,
            &opt.llm_model,
            video_path,
            &scenes,
            &juqing,
            &kaitou_wenan,
            opt.ratio_percent,
            &opt.yasuo_mode,
            opt.yasuo_think,
            &opt.lang_name,
            opt.jieshuo_req.as_deref(),
        )
        .await?
    } else {
        build_plain_zhengpian_llm(cfg, &opt.llm_model, video_path, &scenes, &juqing, &kaitou_wenan, &opt.yasuo_mode, opt.yasuo_think).await?
    };
    let mut combined = kaitou_items;
    combined.extend(zhengpian);
    if let Some((jw_path, jw_dur)) = &opt.jiewei_video {
        let d = if *jw_dur <= 0.0 { 5.0 } else { *jw_dur };
        combined.push(PipeiItem {
            id: 0,
            kind: "hua".into(),
            text: String::new(),
            org: String::new(),
            video_path: jw_path.clone(),
            cover_path: String::new(),
            sta: 0.0,
            end: round2(d),
            duration: round2(d),
        });
    }
    if combined.is_empty() {
        return Err("AI生成失败：没有可导出的内容，请重试。".into());
    }
    for (i, it) in combined.iter_mut().enumerate() {
        it.id = i as i32 + 1;
    }
    Ok(combined)
}

/// 解析视频（供 /api/duanju/analyze）：识别字幕缓存 → 多模态识别场景 → 构建子片段 → 剧情分析。
/// 返回 `(场景分组, 子片段, 剧情数据)`。
pub async fn analyze_video(
    cfg: &sj_core::Config,
    api_key: &str,
    video_path: &str,
    video_model: &str,
) -> Result<(Vec<SceneGroup>, Vec<DuanjuScene>, JuqingData), String> {
    let srt_items: Vec<(f64, f64, String)> = crate::asr_rec::read_cache(Path::new(video_path))
        .map(|v| v.into_iter().map(|s| (s.start, s.end, s.text)).collect())
        .unwrap_or_default();
    let srt_text = if srt_items.is_empty() { None } else { Some(srt_text_of(&srt_items)) };
    let groups = recognize_scene_groups(video_model, api_key, Path::new(video_path), srt_text.as_deref())
        .await
        .map_err(|e| format!("{e:#}"))?;
    let scenes = if srt_items.is_empty() {
        build_scenes_from_groups(&groups)
    } else {
        build_scenes_from_srt(&srt_items, &groups)
    };
    let juqing = analyze_juqing_llm(cfg, video_model, &scenes).await?;
    Ok((groups, scenes, juqing))
}

// ──────────────────────────── 导出：PipeiItem → 逐段裁切归一 → 拼接基础画面（无音轨，供配音/字幕叠加）────────────────────────────

/// 单个时间段裁切的 ffmpeg 参数（对应源视频任意路径；统一 分辨/帧率/像素格式/无音轨）。
/// `target` = 该段在成片时间轴上的目标时长（原版三档变速后的长度）；与源长度相同则原速。
pub fn build_segment_args(
    ffmpeg_input: &str,
    src_start: f64,
    src_end: f64,
    target: f64,
    width: u32,
    height: u32,
    fps: f64,
    out: &str,
) -> Vec<String> {
    let w = width.max(2) / 2 * 2;
    let h = height.max(2) / 2 * 2;
    let src_len = (src_end - src_start).max(0.01);
    let ratio = if target > 0.05 { target / src_len } else { 1.0 };
    let mut vf = format!(
        "scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,setsar=1"
    );
    if (ratio - 1.0).abs() > 0.005 {
        vf.push_str(&format!(",setpts=PTS*{ratio:.6}"));
    }
    vf.push_str(&format!(",fps={fps},format=yuv420p"));
    vec![
        "-y".into(),
        "-ss".into(),
        format!("{:.3}", src_start.max(0.0)),
        "-t".into(),
        format!("{:.3}", src_len),
        "-i".into(),
        ffmpeg_input.to_string(),
        "-vf".into(),
        vf,
        "-t".into(),
        format!("{:.3}", target.max(0.05)),
        "-an".into(),
        "-c:v".into(),
        "libx264".into(),
        "-preset".into(),
        "veryfast".into(),
        "-crf".into(),
        "20".into(),
        "-pix_fmt".into(),
        "yuv420p".into(),
        out.to_string(),
    ]
}

/// 把 PipeiItem 列表渲染成"无声基础成片"：逐段裁切（每段可来自不同 video_path：正片/狗血开头素材/结尾成片）→ concat。
/// `targets` = 每段目标时长（配音时长 + 留白）；给了就按原版三档变速（`CalculateSubSegments`）把画面拉到目标长度。
/// 空列表或全部时长为 0 时报错。
pub async fn render_base_video(
    ffmpeg: &Path,
    items: &[PipeiItem],
    targets: Option<&[f64]>,
    default_video: &str,
    width: u32,
    height: u32,
    fps: f64,
    work: &Path,
) -> Result<PathBuf, String> {
    if items.is_empty() {
        return Err("没有可导出的片段。".into());
    }
    tokio::fs::create_dir_all(work).await.map_err(|e| format!("创建工作目录失败: {e}"))?;
    let mut list_txt = String::new();
    let mut n = 0;
    for (idx, it) in items.iter().enumerate() {
        let dur = it.end - it.sta;
        if dur <= 0.01 {
            continue;
        }
        let src = if it.video_path.trim().is_empty() { default_video } else { it.video_path.as_str() };
        if !Path::new(src).is_file() {
            return Err(format!("片段源视频不存在: {src}"));
        }
        // 只有解说段（有配音）才参与变速；目标时长缺省 = 原区间
        let target = match (targets, it.kind.as_str()) {
            (Some(t), "narration") => t.get(idx).copied().filter(|v| *v > 0.05),
            _ => None,
        };
        let next_sta = items.get(idx + 1).map(|x| x.sta);
        let piece = crate::timeline::Piece { sta: it.sta, end: it.end, target };
        let (s_start, s_end, tgt) = crate::timeline::plan_piece(&piece, next_sta).unwrap_or((it.sta, it.end, dur));
        n += 1;
        let seg = work.join(format!("seg_{:04}.mp4", n));
        let args = build_segment_args(src, s_start, s_end, tgt, width, height, fps, &seg.to_string_lossy());
        let out = tokio::process::Command::new(ffmpeg)
            .args(&args)
            .output()
            .await
            .map_err(|e| format!("启动 ffmpeg 失败: {e}"))?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            let tail: Vec<&str> = err.lines().rev().take(5).collect();
            return Err(format!("裁切片段 #{} 失败: {}", it.id, tail.join(" | ")));
        }
        list_txt.push_str(&format!("file '{}'\n", seg.to_string_lossy().replace('\'', "'\\''")));
    }
    if n == 0 {
        return Err("没有有效时长的片段。".into());
    }
    let list_file = work.join("concat.txt");
    tokio::fs::write(&list_file, list_txt).await.map_err(|e| format!("写 concat 列表失败: {e}"))?;
    let out_mp4 = work.join("base_video.mp4");
    let args = vec![
        "-y".to_string(),
        "-f".into(),
        "concat".into(),
        "-safe".into(),
        "0".into(),
        "-i".into(),
        list_file.to_string_lossy().to_string(),
        "-c".into(),
        "copy".into(),
        out_mp4.to_string_lossy().to_string(),
    ];
    let out = tokio::process::Command::new(ffmpeg)
        .args(&args)
        .output()
        .await
        .map_err(|e| format!("启动 ffmpeg 拼接失败: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("拼接基础画面失败: {}", err.lines().rev().take(5).collect::<Vec<_>>().join(" | ")));
    }
    Ok(out_mp4)
}

// ──────────────────────────── 导出：配音（微软 TTS）+ 分段音轨 + 合成成片 ────────────────────────────

async fn ff_run(ffmpeg: &Path, args: &[String], what: &str) -> Result<(), String> {
    let out = tokio::process::Command::new(ffmpeg)
        .args(args)
        .output()
        .await
        .map_err(|e| format!("启动 ffmpeg 失败（{what}）: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("{what} 失败: {}", err.lines().rev().take(6).collect::<Vec<_>>().join(" | ")));
    }
    Ok(())
}

/// 每段生成的音轨都统一为 44100Hz 立体声 16bit wav，时长严格等于片段时长（不足补静音、超出截断）。
async fn make_silence_wav(ffmpeg: &Path, dur: f64, out: &Path) -> Result<(), String> {
    let args = vec![
        "-y".into(), "-f".into(), "lavfi".into(), "-i".into(), "anullsrc=r=44100:cl=stereo".into(),
        "-t".into(), format!("{:.3}", dur.max(0.01)),
        "-c:a".into(), "pcm_s16le".into(), out.to_string_lossy().to_string(),
    ];
    ff_run(ffmpeg, &args, "生成静音段").await
}

async fn fit_audio_to_dur(ffmpeg: &Path, input: &Path, dur: f64, out: &Path) -> Result<(), String> {
    let args = vec![
        "-y".into(), "-i".into(), input.to_string_lossy().to_string(),
        "-af".into(), format!("aresample=44100,apad,atrim=0:{:.3}", dur.max(0.01)),
        "-ac".into(), "2".into(), "-ar".into(), "44100".into(), "-c:a".into(), "pcm_s16le".into(),
        out.to_string_lossy().to_string(),
    ];
    ff_run(ffmpeg, &args, "对齐段落音频时长").await
}

/// 一段配音产物（`wav` 已裁首尾静音；`dur` = 实际口播时长）
#[derive(Debug, Clone)]
pub struct DubClip {
    pub wav: PathBuf,
    pub dur: f64,
}

/// 原版 `DubAllAsync`：只给解说段配音（按「配音方式」选的平台合成 → 裁首尾静音）。
/// 对白 / 画面段不配音（合流时抽源视频原声）。返回与 `items` 等长的列表。
pub async fn dub_items(
    ffmpeg: &Path,
    items: &[PipeiItem],
    tts: &crate::tts_block::TtsKind,
    work: &Path,
) -> Result<Vec<Option<DubClip>>, String> {
    tokio::fs::create_dir_all(work)
        .await
        .map_err(|e| format!("创建工作目录失败: {e}"))?;
    // 原版 `DuanJuJieshuo:2743` 的并发档：本机 CosyVoice 克隆独占 1 路，其它平台 2 路
    let conc = if matches!(tts, crate::tts_block::TtsKind::Cosy { .. }) { 1 } else { 2 };
    let tts = std::sync::Arc::new(tts.clone());
    let all = std::sync::Arc::new(items.to_vec());
    let mut out: Vec<Option<DubClip>> = vec![None; items.len()];
    let mut errs: Vec<String> = Vec::new();

    // 原版 `DubVerifyHelper.VerifyAndRetryAsync`：把「该配没配上」的段整批重配，最多 5 轮
    for attempt in 1..=5u32 {
        let todo: Vec<usize> = (0..items.len())
            .filter(|&i| {
                let it = &items[i];
                out[i].is_none()
                    && it.kind == "narration"
                    && !it.text.trim().is_empty()
                    && it.end - it.sta > 0.01
            })
            .collect();
        if todo.is_empty() {
            break;
        }
        if attempt > 1 {
            tokio::time::sleep(std::time::Duration::from_millis(600)).await;
        }
        let gate = std::sync::Arc::new(tokio::sync::Semaphore::new(conc));
        let mut handles = Vec::new();
        for i in todo {
            let gate = gate.clone();
            let tts = tts.clone();
            let items = all.clone();
            let ffmpeg = ffmpeg.to_path_buf();
            let work = work.to_path_buf();
            handles.push(tokio::spawn(async move {
                let _permit = match gate.acquire_owned().await {
                    Ok(p) => p,
                    Err(_) => return (i, Err("并发闸门已关闭".to_string())),
                };
                let it = &items[i];
                let n = i + 1;
                let bytes = match tts.synth(it.text.trim()).await {
                    Ok(b) => b,
                    Err(e) => return (i, Err(format!("{} 配音失败（#{}）: {e:#}", tts.name(), it.id))),
                };
                let src = work.join(format!("tts_{:04}.src", n));
                if let Err(e) = tokio::fs::write(&src, &bytes).await {
                    return (i, Err(format!("写配音缓存失败: {e}")));
                }
                let clip_wav = work.join(format!("tts_{:04}.wav", n));
                let d = match crate::tts_block::finalize_clip_wav(&ffmpeg, &src, &clip_wav).await {
                    Ok(d) => d,
                    Err(e) => return (i, Err(format!("配音后处理失败（#{}）: {e:#}", it.id))),
                };
                let _ = tokio::fs::remove_file(&src).await;
                if d <= 0.0 {
                    return (i, Err(format!("配音时长为 0（#{}）", it.id)));
                }
                (i, Ok(DubClip { wav: clip_wav, dur: d }))
            }));
        }
        for h in handles {
            match h.await {
                Ok((i, Ok(clip))) => out[i] = Some(clip),
                Ok((_, Err(e))) => errs.push(e),
                Err(e) => errs.push(format!("配音任务异常终止: {e}")),
            }
        }
    }
    // 原版只把失败写进 `log/peiyin.txt` 然后继续出片（缺配音的段走原片时长）；
    // 这里同样不中断导出，但把失败原因带到 stderr，方便定位。
    for e in &errs {
        eprintln!("[duanju] 配音重试后仍失败: {e}");
    }
    let missing = out.iter().filter(|d| d.is_none()).count();
    if missing > 0 {
        eprintln!("[duanju] 有 {missing} 段最终没有配音，按原版降级用原片时长");
    }
    Ok(out)
}

/// 每段在成片时间轴上的目标时长：解说段 = 配音时长 + 留白（原版 `item.duration + EndPaddingMs/1000`），
/// 无配音的段 = 原片区间长度。
pub fn plan_targets(items: &[PipeiItem], dubs: &[Option<DubClip>], pad_sec: f64) -> Vec<f64> {
    items
        .iter()
        .enumerate()
        .map(|(i, it)| {
            let src = (it.end - it.sta).max(0.01);
            match dubs.get(i).and_then(|d| d.as_ref()) {
                Some(d) if d.dur > 0.0 => (d.dur + pad_sec.max(0.0)).max(0.2),
                _ => src,
            }
        })
        .collect()
}

/// 逐段音轨（配音 / 原声 / 静音）对齐到 `targets` 后拼成整条音轨，再与 `base_video.mp4` 合流
/// （视频流直接拷贝，音频 AAC 192k）。
pub async fn mux_av(
    ffmpeg: &Path,
    items: &[PipeiItem],
    dubs: &[Option<DubClip>],
    targets: &[f64],
    default_video: &str,
    base_video: &Path,
    work: &Path,
    out_mp4: &Path,
) -> Result<PathBuf, String> {
    let mut list_txt = String::new();
    let mut n = 0usize;
    for (i, it) in items.iter().enumerate() {
        let dur = it.end - it.sta;
        if dur <= 0.01 {
            continue;
        }
        let target = targets.get(i).copied().unwrap_or(dur).max(0.05);
        n += 1;
        let out_wav = work.join(format!("aud_{:04}.wav", n));
        if it.kind == "narration" {
            match dubs.get(i).and_then(|d| d.clone()) {
                Some(dub) => fit_audio_to_dur(ffmpeg, &dub.wav, target, &out_wav).await?,
                None => make_silence_wav(ffmpeg, target, &out_wav).await?,
            }
        } else {
            let src = if it.video_path.trim().is_empty() { default_video } else { it.video_path.as_str() };
            let extract = vec![
                "-y".into(),
                "-ss".into(), format!("{:.3}", it.sta.max(0.0)),
                "-t".into(), format!("{:.3}", dur),
                "-i".into(), src.to_string(),
                "-vn".into(), "-af".into(), format!("aresample=44100,apad,atrim=0:{:.3}", target),
                "-ac".into(), "2".into(), "-ar".into(), "44100".into(), "-c:a".into(), "pcm_s16le".into(),
                out_wav.to_string_lossy().to_string(),
            ];
            if ff_run(ffmpeg, &extract, "抽取原声").await.is_err() {
                make_silence_wav(ffmpeg, target, &out_wav).await?;
            }
        }
        list_txt.push_str(&format!("file '{}'\n", out_wav.to_string_lossy().replace('\'', "'\\''")));
    }
    if n == 0 {
        return Err("没有可导出的片段。".into());
    }
    let list_file = work.join("audio_concat.txt");
    tokio::fs::write(&list_file, list_txt).await.map_err(|e| format!("写音频列表失败: {e}"))?;
    let full_wav = work.join("full_audio.wav");
    let concat_args = vec![
        "-y".into(), "-f".into(), "concat".into(), "-safe".into(), "0".into(),
        "-i".into(), list_file.to_string_lossy().to_string(),
        "-c:a".into(), "pcm_s16le".into(), full_wav.to_string_lossy().to_string(),
    ];
    ff_run(ffmpeg, &concat_args, "拼接整条音轨").await?;
    let _ = tokio::fs::create_dir_all(out_mp4.parent().unwrap_or(work)).await;
    let mux_args = vec![
        "-y".into(),
        "-i".into(), base_video.to_string_lossy().to_string(),
        "-i".into(), full_wav.to_string_lossy().to_string(),
        "-c:v".into(), "copy".into(),
        "-c:a".into(), "aac".into(), "-b:a".into(), "192k".into(),
        "-shortest".into(),
        out_mp4.to_string_lossy().to_string(),
    ];
    ff_run(ffmpeg, &mux_args, "视频音频合流").await?;
    Ok(out_mp4.to_path_buf())
}

/// 兼容入口：配音 → 目标时长 → 与已渲染的 `base_video.mp4` 合流（不做二次变速）。
pub async fn dub_and_mux(
    ffmpeg: &Path,
    items: &[PipeiItem],
    default_video: &str,
    tts: &crate::tts_block::TtsKind,
    base_video: &Path,
    work: &Path,
    out_mp4: &Path,
) -> Result<PathBuf, String> {
    let dubs = dub_items(ffmpeg, items, tts, work).await?;
    let targets = plan_targets(items, &dubs, 0.0);
    mux_av(ffmpeg, items, &dubs, &targets, default_video, base_video, work, out_mp4).await
}

// ──────────────────────────── 导出：字幕行 / 烧录 / 剪映草稿 ────────────────────────────

/// 成片字幕行（绝对时间轴）：解说段文案按原版 `SplitTextByPunctuation` 切块后，按字占比铺满该段。
pub fn narration_lines(items: &[PipeiItem], targets: &[f64], max_chars: usize) -> Vec<crate::direct::SubLine> {
    let mut out: Vec<crate::direct::SubLine> = Vec::new();
    let mut cursor = 0.0f64;
    for (i, it) in items.iter().enumerate() {
        let t = targets.get(i).copied().unwrap_or((it.end - it.sta).max(0.01)).max(0.01);
        if it.kind == "narration" && !it.text.trim().is_empty() {
            for s in crate::clips::subtitle_segments(it.text.trim(), cursor, t, max_chars) {
                if !s.text.trim().is_empty() {
                    out.push(crate::direct::SubLine { text: s.text, start: s.start, end: s.end });
                }
            }
        }
        cursor += t;
    }
    out
}

/// 把解说字幕烧进成片（成片音轨已就绪，`-c:a copy`）。返回 `work/final_subtitled.mp4`。
#[allow(clippy::too_many_arguments)]
pub async fn burn_subtitles(
    ffmpeg: &Path,
    task: &sj_core::settings::TaskSettings,
    video: &Path,
    lines: &[crate::direct::SubLine],
    keywords: &[String],
    width: u32,
    height: u32,
    fonts_dir: Option<&Path>,
    work: &Path,
) -> Result<PathBuf, String> {
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(7);
    let mut rng = crate::direct::Rng::new(seed);
    let no_huazi: Vec<crate::direct::HuaziItem> = Vec::new();
    crate::direct::build_seg_ass(work, lines, task, keywords, &no_huazi, width, height, &mut rng)
        .map_err(|e| format!("生成字幕 ASS 失败: {e:#}"))?;
    let fonts = match fonts_dir {
        Some(d) if d.is_dir() => {
            let s = d.to_string_lossy().replace('\\', "/").replace(':', "\\:");
            format!(":fontsdir='{s}'")
        }
        _ => String::new(),
    };
    let out = work.join("final_subtitled.mp4");
    let args = vec![
        "-hide_banner".into(), "-loglevel".into(), "error".into(), "-y".into(),
        "-i".into(), video.to_string_lossy().to_string(),
        "-vf".into(), format!("ass=filename='full.ass'{fonts}"),
        "-c:v".into(), "libx264".into(), "-crf".into(), "18".into(), "-preset".into(), "veryfast".into(),
        "-pix_fmt".into(), "yuv420p".into(),
        "-c:a".into(), "copy".into(),
        "-movflags".into(), "+faststart".into(),
        out.to_string_lossy().to_string(),
    ];
    let o = tokio::process::Command::new(ffmpeg)
        .current_dir(work)
        .args(&args)
        .output()
        .await
        .map_err(|e| format!("启动 ffmpeg 烧录失败: {e}"))?;
    if !o.status.success() {
        let err = String::from_utf8_lossy(&o.stderr);
        return Err(format!("字幕烧录失败: {}", err.lines().rev().take(6).collect::<Vec<_>>().join(" | ")));
    }
    Ok(out)
}

/// 短剧导出剪映草稿的上下文（对应原版 `ExportJianyingNewAsync(draftName, jianyingDir, pipeiPath, cfg, bgms)`）
pub struct DuanjuDraft<'a> {
    pub root: &'a Path,
    pub name: &'a str,
    pub jy: &'a sj_core::settings::JianyingCfg,
    pub task: &'a sj_core::settings::TaskSettings,
    pub main_video: &'a str,
    pub main_w: u32,
    pub main_h: u32,
    pub main_dur: f64,
    pub bag: Option<&'a Path>,
    pub bgm_dir: &'a str,
    pub ffmpeg: &'a Path,
    pub ffprobe: &'a Path,
}

/// 短剧导出剪映草稿（原版 `ExportJianyingNewAsync` → `ExportJianYing.Export`）：
/// 逐段源视频（正片 / 开头素材 / 结尾成片）+ 配音 wav + 三档变速子段 + 字幕文本 + 关键词 + 花字 + BGM。
pub async fn export_draft(
    cfg: &sj_core::Config,
    model: &str,
    o: &DuanjuDraft<'_>,
    items: &[PipeiItem],
    dubs: &[Option<DubClip>],
    targets: &[f64],
) -> Result<PathBuf, String> {
    if items.is_empty() {
        return Err("剪映草稿：没有可导出的片段。".into());
    }
    let mut draft_items: Vec<crate::jianying_draft::DraftItem> = Vec::new();
    let mut item_videos: Vec<String> = Vec::new();
    for (i, it) in items.iter().enumerate() {
        let dub = dubs.get(i).and_then(|d| d.clone());
        draft_items.push(crate::jianying_draft::DraftItem {
            kind: it.kind.clone(),
            text: it.text.clone(),
            sta: it.sta,
            end: it.end,
            audio: dub.as_ref().map(|d| d.wav.clone()),
            audio_dur: match &dub {
                Some(d) => d.dur,
                None => targets.get(i).copied().unwrap_or(it.end - it.sta),
            },
        });
        item_videos.push(if it.video_path.trim().is_empty() { o.main_video.to_string() } else { it.video_path.clone() });
    }

    // 关键词：`UseKeyword && UsePackaging` → AI 提取（原版 ExtractKeywordsAsync，失败即清空）
    let mut jy_cfg = o.jy.clone();
    if jy_cfg.use_keyword && jy_cfg.use_packaging {
        let lines: Vec<(usize, String, f64)> = draft_items
            .iter()
            .enumerate()
            .filter(|(_, it)| it.kind == "narration" && !it.text.trim().is_empty())
            .take(30)
            .map(|(i, it)| (i, it.text.trim().to_string(), 0.0))
            .collect();
        match crate::task::extract_keywords_llm_lines(cfg, model, &lines).await {
            Ok(k) => jy_cfg.keywords = k,
            Err(_) => jy_cfg.keywords = Vec::new(),
        }
    }

    // BGM：`UseBgm` 且曲库非空；BgmIndex > 0 取指定首，== 0 走 AI 匹配（失败回退第一首）
    let mut bgm_path: Option<PathBuf> = None;
    if jy_cfg.use_bgm {
        let dir = if !o.bgm_dir.trim().is_empty() {
            o.bgm_dir.to_string()
        } else if let Some(bd) = cfg.base_data_dir() {
            bd.join("JyBag").join("Bgm").to_string_lossy().to_string()
        } else {
            String::new()
        };
        let bgms = crate::task::list_bgm_dir(&dir);
        if !bgms.is_empty() {
            if jy_cfg.bgm_index > 0 {
                let idx = (jy_cfg.bgm_index as usize) - 1;
                bgm_path = bgms.get(idx).map(|b| b.path.clone());
            } else {
                let lines: Vec<(usize, String, f64)> = draft_items
                    .iter()
                    .enumerate()
                    .filter(|(_, it)| it.kind == "narration" && !it.text.trim().is_empty())
                    .map(|(i, it)| (i, it.text.trim().to_string(), 0.0))
                    .collect();
                bgm_path = match crate::task::match_bgm_llm_lines(cfg, model, &lines, &bgms).await {
                    Ok(Some(b)) => Some(b),
                    _ => bgms.first().map(|b| b.path.clone()),
                };
            }
        }
    }
    let (bgm_arg, bgm_dur) = match bgm_path.as_deref() {
        Some(b) => match sj_media::probe(o.ffprobe, b) {
            Ok(i) if i.duration > 0.0 => (Some(b), i.duration),
            _ => (None, 0.0),
        },
        None => (None, 0.0),
    };

    // 花字：`UseHuazi && UsePackaging` → 资源包模板 + AI 匹配（原版 MatchHuaziFromConfigAsync）
    let mut jy_huazi: Vec<crate::huazi::HuaziMatched> = Vec::new();
    if jy_cfg.use_huazi && jy_cfg.use_packaging {
        if let Some(bag) = o.bag.filter(|p| p.is_dir()) {
            let templates = crate::huazi::load_templates(bag);
            if !templates.is_empty() {
                let fonts = crate::huazi::load_font_items(bag);
                if let Ok(v) = crate::huazi::match_huazi_jianying(
                    cfg,
                    model,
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
                    jy_huazi = v;
                }
            }
        }
    }

    let dv = crate::jianying_draft::DraftVideo {
        path: o.main_video.to_string(),
        width: o.main_w,
        height: o.main_h,
        duration: o.main_dur,
    };
    let req = crate::jianying_draft::DraftReq {
        root: o.root,
        name: o.name,
        cfg: &jy_cfg,
        items: &draft_items,
        video: &dv,
        item_videos: Some(&item_videos),
        bgm: bgm_arg,
        bgm_dur,
        cover_jpg: None,
        ffmpeg: o.ffmpeg,
        ffprobe: o.ffprobe,
        bag: o.bag,
        huazi: &jy_huazi,
        cover_video: None,
        cover_dur: 0.0,
    };
    crate::jianying_draft::export(&req).map_err(|e| format!("{e:#}"))
}
