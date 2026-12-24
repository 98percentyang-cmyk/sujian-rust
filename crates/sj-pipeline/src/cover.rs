//! 封面生成：类型化提示词 + 审核安全处理。
//!
//! 设计原则：
//!   * 文案（主标题/副标题）由文案模型产出，保证和视频内容强相关
//!   * 生图提示词按内容类型（影视/历史/生活/科普…）给不同画面语言与字体气质
//!   * 横竖两版分别描述版式：竖版标题在上、横版标题在左，避免文字压脸/压边
//!   * 出图后仍保留 ffmpeg 版式作为失败回退，AI 不可用不影响出片

use sj_ai::CoverCopy;

/// 广告法/平台高频违规词 → 安全替换（命中即换，不阻断流程）
const BANNED: &[(&str, &str)] = &[
    ("第一", "头一个"),
    ("最", "很"),
    ("绝对", "基本"),
    ("100%", "几乎"),
    ("百分百", "几乎"),
    ("根治", "缓解"),
    ("治愈", "温暖"),
    ("永久", "长久"),
    ("国家级", "高规格"),
    ("世界级", "高水准"),
    ("顶级", "高水准"),
    ("唯一", "少见的"),
    ("独家", "少见的"),
    ("史无前例", "少见的"),
    ("秒杀", "便宜"),
    ("史上最", "少见的"),
];

/// 按内容类型返回（画面语言, 标题字体气质）
pub fn genre_style(genre: &str) -> (&'static str, &'static str) {
    let g = genre;
    if g.contains("历史") || g.contains("纪录") || g.contains("人文") {
        (
            "年代质感，做旧色调（暗金、土黄、墨绿），实景光影厚重，考究的旧时服饰与器物，轻微胶片颗粒，纪实摄影构图",
            "标题用宋体或楷体气质，暗金色描边，字距略宽，庄重不花哨",
        )
    } else if g.contains("科普") || g.contains("知识") || g.contains("科技") {
        (
            "科技感，干净的深蓝到青绿渐变背景，几何光效与细线框元素，主体居中偏右，高清晰度，信息图气质",
            "标题用无衬线超粗黑体，白色或荧光青，干净利落，可加一条细色块衬底",
        )
    } else if g.contains("生活") || g.contains("日常") || g.contains("美食") {
        (
            "真实生活场景，自然光与暖色调，烟火气，浅景深虚化背景，人物自然表情，生活纪实质感",
            "标题用粗圆体，暖白色，带柔和深色描边，亲和力强",
        )
    } else if g.contains("情感") || g.contains("治愈") || g.contains("亲情") {
        (
            "柔和逆光，浅景深，暖调低饱和，人物情绪特写（眼神/手部细节），空气感，电影感柔光",
            "标题用细黑体加大字距，白色；副标题用手写体气质，小而克制",
        )
    } else if g.contains("悬疑") || g.contains("惊悚") || g.contains("案件") {
        (
            "低调摄影，单侧硬光切开黑暗，冷蓝与暗红点缀，烟雾与颗粒，高对比，局部失焦，压迫感构图",
            "标题用锐利黑体，白色描边加一道红色划线点缀，字距紧",
        )
    } else if g.contains("搞笑") || g.contains("喜剧") || g.contains("沙雕") {
        (
            "高饱和明亮配色，夸张表情与动作，漫画式描边光影，画面活跃有速度感",
            "标题用立体字效果，撞色（黄底黑字或红黄渐变），活泼",
        )
    } else {
        (
            "电影海报质感，胶片颗粒，强明暗对比，浅景深人物半身特写，情绪张力强，冷色调为主辅以暖光点缀",
            "标题用超粗黑体或毛笔书法感字体，白色描边加轻微外发光，力量感强",
        )
    }
}

/// 文本清洗：去引号、压空白、截断到指定字数
fn clean(s: &str, max: usize) -> String {
    let t: String = s
        .trim()
        .trim_matches(|c| c == '「' || c == '」' || c == '『' || c == '』' || c == '"' || c == '“' || c == '”')
        .trim()
        .chars()
        .filter(|c| *c != '\n' && *c != '\r')
        .collect();
    let mut out: String = t.chars().take(max).collect();
    if t.chars().count() > max {
        out = out.trim_end_matches(|c: char| c == '，' || c == '。' || c == '、').to_string();
    }
    out
}

/// 违规词替换 + 长度收敛，返回清洗后的文案包
pub fn sanitize(mut c: CoverCopy) -> CoverCopy {
    let fix = |s: &str| {
        let mut t = s.to_string();
        for (bad, good) in BANNED {
            if t.contains(bad) {
                t = t.replace(bad, good);
            }
        }
        t
    };
    c.genre = clean(&c.genre, 8);
    c.title = clean(&fix(&clean(&c.title, 12)), 10);
    c.sub = clean(&fix(&clean(&c.sub, 20)), 16);
    c.visual = fix(c.visual.trim());
    c.palette = c.palette.trim().to_string();
    c
}

/// 拼生图提示词
/// - `ratio`: "9:16" / "16:9"
/// - `with_ref`: 是否给了首帧参考图（图生图时要交代「保持参考图的人物与场景」）
pub fn build_prompt(c: &CoverCopy, ratio: &str, with_ref: bool) -> String {
    let (scene, typo) = genre_style(&c.genre);
    let vertical = ratio.starts_with("9");
    let layout = if vertical {
        "竖版 9:16 构图：主标题放在画面上方约 1/5 处居中，副标题紧贴主标题下方；人物与场景占画面中下部；标题所在区域要压暗或留出干净背景，保证白字清晰可读"
    } else {
        "横版 16:9 构图：主标题放在画面左侧或上方的空白区，副标题紧跟其下；主体人物在画面右侧或中下部；标题区压暗，保证文字清晰"
    };
    let ref_line = if with_ref {
        "以参考图里的人物外貌、服装、环境为基础，保持人物身份一致，重新打光与构图，做成海报级封面"
    } else {
        "按描述重建一个可信的真实场景，人物要具体（年龄、衣着、神态），不要塑料感的通脸"
    };
    let orient = if vertical { "竖版" } else { "横版" };
    format!(
        "电影级海报质感的人像摄影封面，{ratio}（{orient}）。\
内容类型：{genre}。\
画面主体：{visual}。\
色调氛围：{palette}。\
画面风格：{scene}。\
{ref_line}。\
{layout}。\
文字内容：主标题「{title}」，副标题「{sub}」。\
字体气质：{typo}。标题必须清晰、笔画完整、不糊字、不写错字、不出现其他任何文字；文字四周至少留出画面宽度 5% 的安全边距，不贴边。\
画面要求：主体明确、有故事感与冲突感、第一眼能抓住人；整体像专业设计师排版的成品封面，不像截图。\
禁止：二维码、平台水印与 logo、真实品牌标识、血腥暴力、暴露、烟酒特写、密集花纹、文字压在人物脸上；\
画面必须完整连续铺满，不得出现拼接缝、竖条或横条的色带、模糊遮挡条、播放器控件、进度条、留白胶带等任何排版残留。",
        ratio = ratio,
        orient = orient,
        genre = if c.genre.is_empty() { "影视" } else { &c.genre },
        visual = c.visual,
        palette = if c.palette.is_empty() { "冷色调为主，暖光点缀" } else { &c.palette },
        scene = scene,
        ref_line = ref_line,
        layout = layout,
        title = c.title,
        sub = c.sub,
        typo = typo
    )
}

/// 生成封面文案的提示词（system / user）
pub fn copy_prompt(script: &str, title_hint: &str, genre_hint: &str) -> (String, String) {
    let system = "你是短视频封面设计师。根据视频文案，输出封面要用的文案包。\
只输出一个 JSON 对象，不要 Markdown、不要解释。字段：\
genre（内容类型，从 影视/历史/生活/科普/情感/悬疑/搞笑 里选一个最贴的）、\
title（主标题，6~10 个汉字，必须是最能勾住人的一句，带冲突或悬念，不要剧透结局）、\
sub（副标题，8~16 个汉字，补充反转或结果，不和主标题重复）、\
visual（画面主体描述，30 字以内，写清谁、在哪、在做什么、什么神态）、\
palette（色调氛围，10 字以内）。\
要求：不夸大、不使用「最/第一/绝对/100%/根治/治愈」这类违规词；不写事实性谣言；标题不要用问号串。";
    let user = format!(
        "视频文案：\n{}\n\n现有标题（可参考也可重写）：{}\n内容类型提示：{}\n请输出封面文案包的 JSON。",
        script.chars().take(1200).collect::<String>(),
        if title_hint.trim().is_empty() { "无" } else { title_hint.trim() },
        if genre_hint.trim().is_empty() { "自行判断" } else { genre_hint.trim() }
    );
    (system.into(), user)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> CoverCopy {
        CoverCopy {
            genre: "影视".into(),
            title: "史上最狠的反击".into(),
            sub: "他被当成小偷，100%的误会".into(),
            visual: "满脸灰尘的男人蹲在墙角借火".into(),
            palette: "冷蓝+暖橙".into(),
        }
    }

    #[test]
    fn sanitize_kills_banned_words() {
        let c = sanitize(sample());
        assert!(!c.title.contains("史上最"));
        assert!(!c.title.contains("最"));
        assert!(!c.sub.contains("100%"));
        assert!(c.title.chars().count() <= 10);
    }

    #[test]
    fn prompt_contains_copy_and_layout() {
        let c = sanitize(sample());
        let p = build_prompt(&c, "9:16", false);
        assert!(p.contains(&c.title));
        assert!(p.contains("9:16"));
        assert!(p.contains("竖版"));
        assert!(p.contains("禁止"));
        assert!(p.contains("不得出现拼接缝"));
        let h = build_prompt(&c, "16:9", true);
        assert!(h.contains("16:9"));
        assert!(h.contains("横版"));
        assert!(h.contains("参考图"));
    }

    #[test]
    fn genre_style_differs() {
        assert_ne!(genre_style("历史").0, genre_style("科普").0);
        assert_ne!(genre_style("搞笑").1, genre_style("悬疑").1);
    }
}
