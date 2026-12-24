//! 微软在线配音真实链路自检（需要外网）。
//!
//! 运行：`cargo test -p sj-ai --test edge_live -- --ignored --nocapture`
//! 成功标准：落盘 mp3 > 8KB，且 ffmpeg 能转成 wav（时长 > 0.8s）。

use sj_ai::{edge_tts, edge_tts_meta, EdgeTts};

const TEXT: &str = "这是微软在线配音的真实链路自检，如果你能听到这句话，说明合成、传输、解码、转码全部正常。";

#[tokio::test]
#[ignore]
async fn live_edge_tts_synthesizes_mp3() {
    let p = EdgeTts { voice: "zh-CN-YunxiNeural".into(), rate: 1.0, pitch: 1.0, volume: 1.0 };
    let t0 = std::time::Instant::now();
    let mp3 = edge_tts(&p, TEXT).await.expect("微软配音合成失败");
    println!("mp3 字节 = {}，耗时 {:.1}s", mp3.len(), t0.elapsed().as_secs_f32());
    assert!(mp3.len() > 8 * 1024, "mp3 太小：{}", mp3.len());
    // mp3 帧同步字 0xFF Ex/Fx
    assert_eq!(mp3[0], 0xFF, "不是合法 mp3 数据");

    let dir = std::path::Path::new(r"C:\sr-out-test\edge_probe");
    std::fs::create_dir_all(dir).unwrap();
    let mp3_path = dir.join("edge_live.mp3");
    let wav_path = dir.join("edge_live.wav");
    std::fs::write(&mp3_path, &mp3).unwrap();

    let ffmpeg = r"C:\Users\Administrator\AppData\Local\Microsoft\WinGet\Links\ffmpeg.exe";
    let st = std::process::Command::new(ffmpeg)
        .args(["-y", "-hide_banner", "-loglevel", "error", "-i"])
        .arg(&mp3_path)
        .args(["-ar", "24000", "-ac", "1"])
        .arg(&wav_path)
        .status()
        .expect("启动 ffmpeg 失败");
    assert!(st.success(), "ffmpeg 转码失败");
    let n = std::fs::metadata(&wav_path).unwrap().len();
    println!("wav 字节 = {}", n);
    assert!(n > 40_000, "wav 太小：{}", n);
}

// ---------------------------------------------------------------- 整段合成实验

/// 从字幕文件还原全部配音文本（去掉 ASS 覆盖标签）
fn load_script(ass: &str) -> Vec<String> {
    let raw = std::fs::read_to_string(ass).expect("读字幕文件失败");
    let mut out = Vec::new();
    for ln in raw.lines() {
        let Some(rest) = ln.strip_prefix("Dialogue:") else { continue };
        let cols: Vec<&str> = rest.splitn(10, ',').collect();
        if cols.len() < 10 {
            continue;
        }
        let mut txt = String::new();
        let mut skip = false;
        for ch in cols[9].chars() {
            match ch {
                '{' => skip = true,
                '}' => skip = false,
                c if !skip => txt.push(c),
                _ => {}
            }
        }
        let t = txt.trim();
        if !t.is_empty() {
            out.push(t.to_string());
        }
    }
    out
}

#[tokio::test]
#[ignore]
async fn live_edge_chunk_bench() {
    let ass = r"C:\Users\Administrator\AppData\Local\SujianRust\work\20261224-200153-测试SV_0\sub.ass";
    let lines = load_script(ass);
    let full: String = lines.join("");
    println!("== 还原 {} 句 / {} 字 / {} 字节", lines.len(), full.chars().count(), full.len());

    let dir = std::path::Path::new(r"C:\sr-out-test\chunkprobe");
    std::fs::create_dir_all(dir).unwrap();
    let p = EdgeTts { voice: "zh-CN-YunjianNeural".into(), rate: 1.25, pitch: 1.0, volume: 1.0 };

    // ---- 1) 整段一次
    let t0 = std::time::Instant::now();
    match edge_tts_meta(&p, &full).await {
        Ok((mp3, wbs)) => {
            let el = t0.elapsed().as_secs_f64();
            std::fs::write(dir.join("full.mp3"), &mp3).ok();
            println!(
                "[整段] 字={} 音频={}B 词边界={} 耗时={:.2}s",
                full.chars().count(),
                mp3.len(),
                wbs.len(),
                el
            );
            for w in wbs.iter().take(8) {
                println!("    {}  start={:.3}s dur={:.3}s", w.text, w.start_sec(), w.duration as f64 / 1e7);
            }
            if let Some(last) = wbs.last() {
                println!("    末词 start={:.3}s → 音频总长≈{:.2}s", last.start_sec(), last.end_sec());
            }
        }
        Err(e) => println!("[整段] 失败：{e:#}"),
    }

    // ---- 2) 660 字 × 4 块并行
    let chars: Vec<char> = full.chars().collect();
    let pieces: Vec<String> = chars.chunks(660).map(|c| c.iter().collect()).collect();
    println!("== 分块：{} 块", pieces.len());
    let t0 = std::time::Instant::now();
    let (r1, r2, r3, r4) = tokio::join!(
        edge_tts_meta(&p, &pieces[0]),
        edge_tts_meta(&p, pieces.get(1).map(|s| s.as_str()).unwrap_or("")),
        edge_tts_meta(&p, pieces.get(2).map(|s| s.as_str()).unwrap_or("")),
        edge_tts_meta(&p, pieces.get(3).map(|s| s.as_str()).unwrap_or("")),
    );
    let el = t0.elapsed().as_secs_f64();
    let mut total = 0usize;
    let mut nwb = 0usize;
    for (i, r) in [r1, r2, r3, r4].into_iter().enumerate() {
        match r {
            Ok((mp3, wbs)) => {
                std::fs::write(dir.join(format!("p{i}.mp3")), &mp3).ok();
                println!("    块{} 音频={}B 词边界={}", i + 1, mp3.len(), wbs.len());
                total += mp3.len();
                nwb += wbs.len();
            }
            Err(e) => println!("    块{} 失败：{e:#}", i + 1),
        }
    }
    println!("[4块并行] 总耗时={:.2}s 合计音频={}B 合计词边界={}", el, total, nwb);
}
