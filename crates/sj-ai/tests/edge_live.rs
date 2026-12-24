//! 微软在线配音真实链路自检（需要外网）。
//!
//! 运行：`cargo test -p sj-ai --test edge_live -- --ignored --nocapture`
//! 成功标准：落盘 mp3 > 8KB，且 ffmpeg 能转成 wav（时长 > 0.8s）。

use sj_ai::{edge_tts, EdgeTts};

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
