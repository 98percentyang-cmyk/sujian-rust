//! 真实链路自检：文案包 → 生图 → 落地两张封面。
//!
//! 需要真实 Key，手动跑：
//!   $env:SJ_LLM_BASE='https://api.openlux.ai/v1'; $env:SJ_LLM_KEY='sk-...';
//!   cargo test -p sj-pipeline --test cover_ai_live -- --ignored --nocapture
//!
//! 断言：文案包主标题非空、两张图都能落地且大于 50 KB。

use std::fs;

#[tokio::test]
#[ignore = "需要真实 API Key，手动跑"]
async fn cover_ai_end_to_end() {
    let base = std::env::var("SJ_LLM_BASE").expect("缺 SJ_LLM_BASE");
    let key = std::env::var("SJ_LLM_KEY").expect("缺 SJ_LLM_KEY");
    let chat_model = std::env::var("SJ_LLM_MODEL").unwrap_or_else(|_| "gpt-6-sol".into());
    let img_model =
        std::env::var("SJ_IMG_MODEL").unwrap_or_else(|_| "doubao-seedream-5-5-261028".into());

    let script = "雨夜，一个满身灰尘的男人蹲在巷子墙角，向路过的人借个火点烟。\
那人却以为他要偷东西，喊来了保安。争执中男人掏出一张旧照片，照片上是他失散多年的弟弟，\
就住在这栋楼里。保安愣住了，围观的人一句话也说不出来。";

    // 1) 文案包
    let (system, user) = sj_pipeline::cover::copy_prompt(script, "", "");
    let o = sj_ai::ChatOpts {
        base: base.clone(),
        key: key.clone(),
        model: chat_model,
        system,
        user,
        temperature: 0.85,
    };
    let raw = sj_ai::cover_copy(&o).await.expect("文案包生成失败");
    let copy = sj_pipeline::cover::sanitize(raw);
    println!("genre={} title={} sub={} visual={} palette={}", copy.genre, copy.title, copy.sub, copy.visual, copy.palette);
    assert!(!copy.title.is_empty(), "主标题不能为空");
    assert!(copy.title.chars().count() <= 10, "主标题要收敛到 10 字内");

    // 2) 两张图
    let dir = std::path::Path::new("C:\\sr-out-test\\cover_probe");
    fs::create_dir_all(dir).unwrap();
    for (ratio, size) in [("9:16", "1080x1920"), ("16:9", "1920x1080")] {
        let prompt = sj_pipeline::cover::build_prompt(&copy, ratio, false);
        let io = sj_ai::ImageOpts {
            base: base.clone(),
            key: key.clone(),
            model: img_model.clone(),
            prompt,
            size: size.to_string(),
            ref_data_url: None,
        };
        let t = std::time::Instant::now();
        let out = sj_ai::gen_image(&io).await.expect("生图失败");
        println!("{} {} → {} 字节 {} ms", ratio, size, out.bytes.len(), t.elapsed().as_millis());
        assert!(out.bytes.len() > 50_000, "{} 出图过小（{} 字节）", ratio, out.bytes.len());
        let p = dir.join(format!("live_{}.jpg", ratio.replace(':', "x")));
        fs::write(&p, &out.bytes).unwrap();
        println!("落地 {}", p.display());
    }
}
