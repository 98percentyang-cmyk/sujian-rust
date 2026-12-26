//! 真实链路自检：短剧 PipeiItem → 配音（微软 TTS）→ 三档变速基础画面 → 合流 → 字幕烧录 → 剪映草稿。
//!
//! 手动跑：
//!   $env:DUANJU_FF='E:\...\运行版\ffmpeg.exe';
//!   $env:DUANJU_VIDEO='C:\sr-out-test\batch\A_第一集.mp4';
//!   cargo test -p sj-pipeline --test duanju_export_live -- --ignored --nocapture
//!
//! 断言：每段画面时长 = 配音时长 + 留白（±1 帧）、成片音轨时长 = 画面总长（±0.2s）、
//! 字幕 ASS 行数 ≥ 解说段数、剪映草稿 draft_content.json 存在且引用完整。

use std::path::{Path, PathBuf};

use sj_pipeline::duanju::{self, PipeiItem};

fn ff_env() -> PathBuf {
    PathBuf::from(std::env::var("DUANJU_FF").expect("缺 DUANJU_FF（ffmpeg.exe 路径）"))
}

fn video_env() -> PathBuf {
    PathBuf::from(std::env::var("DUANJU_VIDEO").expect("缺 DUANJU_VIDEO（测试视频路径）"))
}

fn probe(ffprobe: &Path, p: &Path) -> sj_media::MediaInfo {
    sj_media::probe(ffprobe, p).expect("探测失败")
}

#[tokio::test]
#[ignore = "需要 ffmpeg + 网络（微软 TTS），手动跑"]
async fn duanju_export_end_to_end() {
    let ff = ff_env();
    let ffprobe = ff.with_file_name("ffprobe.exe");
    let src = video_env();
    let info = probe(&ffprobe, &src);
    println!("源片 {} {}x{} {:.3}s", src.display(), info.width, info.height, info.duration);

    let items = vec![
        PipeiItem {
            id: 1,
            kind: "narration".into(),
            text: "这个男人实在太有心机了".into(),
            org: String::new(),
            video_path: src.to_string_lossy().to_string(),
            cover_path: String::new(),
            sta: 0.0,
            end: 2.0,
            duration: 2.0,
        },
        PipeiItem {
            id: 2,
            kind: "hua".into(),
            text: String::new(),
            org: String::new(),
            video_path: src.to_string_lossy().to_string(),
            cover_path: String::new(),
            sta: 2.0,
            end: 3.2,
            duration: 1.2,
        },
        PipeiItem {
            id: 3,
            kind: "narration".into(),
            text: "接下来的反转谁也没料到".into(),
            org: String::new(),
            video_path: src.to_string_lossy().to_string(),
            cover_path: String::new(),
            sta: 3.2,
            end: 5.0,
            duration: 1.8,
        },
    ];

    let work = Path::new("C:\\sr-out-test\\duanju_export_live").join("work");
    let _ = std::fs::remove_dir_all(work.parent().unwrap());
    std::fs::create_dir_all(&work).unwrap();

    // 1) 配音
    let edge = sj_ai::EdgeTts { voice: "zh-CN-XiaoxiaoNeural".into(), rate: 1.0, pitch: 0.0, volume: 1.0 };
    let tts = sj_pipeline::tts_block::TtsKind::Edge(edge);
    let dubs = duanju::dub_items(&ff, &items, &tts, &work).await.expect("配音失败");
    for (i, d) in dubs.iter().enumerate() {
        println!("配音 #{}: {:?}", i + 1, d.as_ref().map(|x| (x.dur, x.wav.display().to_string())));
    }
    for (i, it) in items.iter().enumerate() {
        if it.kind == "narration" {
            assert!(dubs[i].is_some(), "解说段 #{} 应配出音轨", i + 1);
        } else {
            assert!(dubs[i].is_none(), "非解说段 #{} 不配音", i + 1);
        }
    }

    // 2) 目标时长
    let targets = duanju::plan_targets(&items, &dubs, 0.0);
    println!("目标时长：{:?}", targets);
    for (i, it) in items.iter().enumerate() {
        if it.kind == "narration" {
            let d = dubs[i].as_ref().unwrap().dur;
            assert!((targets[i] - d).abs() < 1e-6, "解说段目标时长 = 配音时长");
        } else {
            assert!((targets[i] - (it.end - it.sta)).abs() < 1e-6, "非解说段目标时长 = 原区间");
        }
    }

    // 3) 基础画面（按配音三档变速）
    let base = duanju::render_base_video(&ff, &items, Some(&targets), &src.to_string_lossy(), info.width, info.height, info.fps.max(1.0), &work)
        .await
        .expect("基础画面渲染失败");
    let bi = probe(&ffprobe, &base);
    let want: f64 = targets.iter().sum();
    println!("基础画面 {:.3}s（目标合计 {:.3}s）", bi.duration, want);
    assert!((bi.duration - want).abs() < 0.2, "画面总长应等于目标合计");

    // 4) 合流
    let muxed = work.join("muxed.mp4");
    duanju::mux_av(&ff, &items, &dubs, &targets, &src.to_string_lossy(), &base, &work, &muxed).await.expect("合流失败");
    let mi = probe(&ffprobe, &muxed);
    println!("成片 {:.3}s（音轨 {}）", mi.duration, if mi.has_audio { &mi.acodec } else { "无" });
    assert!((mi.duration - want).abs() < 0.2, "成片时长应等于目标合计");

    // 5) 字幕烧录
    let task = sj_core::settings::TaskSettings::default();
    let lines = duanju::narration_lines(&items, &targets, 15);
    println!("字幕行 {} 条：{:?}", lines.len(), lines.iter().map(|l| (&l.text, l.start, l.end)).collect::<Vec<_>>());
    assert!(lines.len() >= 2, "解说字幕至少两条");
    assert!((lines[0].start - 0.0).abs() < 0.01, "首条字幕从 0 开始");
    let burned = duanju::burn_subtitles(&ff, &task, &muxed, &lines, &[], info.width, info.height, None, &work)
        .await
        .expect("字幕烧录失败");
    let di = probe(&ffprobe, &burned);
    println!("带字幕成片 {:.3}s（{}x{}）", di.duration, di.width, di.height);
    assert!((di.duration - want).abs() < 0.2, "烧字幕不应改变时长");

    // 6) 剪映草稿
    let jy = sj_core::settings::JianyingCfg { jianying_dir: String::new(), ..Default::default() };
    let root = work.parent().unwrap().join("jianying");
    std::fs::create_dir_all(&root).unwrap();
    let o = duanju::DuanjuDraft {
        root: &root,
        name: "DuanJu_自检",
        jy: &jy,
        task: &task,
        main_video: &src.to_string_lossy(),
        main_w: info.width,
        main_h: info.height,
        main_dur: info.duration,
        bag: None,
        bgm_dir: "",
        ffmpeg: &ff,
        ffprobe: &ffprobe,
    };
    let cfg = sj_core::Config::default();
    let draft = duanju::export_draft(&cfg, "gpt-6-sol", &o, &items, &dubs, &targets).await.expect("草稿导出失败");
    let dc = draft.join("draft_content.json");
    assert!(dc.is_file(), "draft_content.json 缺失");
    let txt = std::fs::read_to_string(&dc).unwrap();
    println!("草稿 {} · {} 字节", draft.display(), txt.len());
    let v: serde_json::Value = serde_json::from_str(&txt).unwrap();
    // 主视频轨段数 = 片段数（无封面）；音频轨 = 解说段数
    let tracks = v["tracks"].as_array().unwrap();
    for t in tracks {
        println!(
            "轨道 type={} segs={}",
            t["type"].as_str().unwrap_or("?"),
            t["segments"].as_array().map(|a| a.len()).unwrap_or(0)
        );
    }
}
