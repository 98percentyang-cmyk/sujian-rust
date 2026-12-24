//! 本机 Python 服务（字幕识别 / 声音克隆）的定位、拉起与探活。
//!
//! 原版的约定（见 BaseData 下各 service.py 的文档注释）：
//!   BaseData\
//!     Whisper\      python_whisper\python.exe   service.py          :6020
//!     CosyVoice\    python_cosyvoice\python.exe  cosyvoice2\service.py :6010
//!
//! 这里全部按"探目录 + 探端口"来做，不写死任何盘符；找不到就静默跳过，
//! 让上层的「本机识别/本机配音」自行报错，而不是让程序起不来。

use std::io::Write;
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct ServiceSpec {
    pub name: &'static str,
    pub port: u16,
    pub python: PathBuf,
    pub script: PathBuf,
    pub workdir: PathBuf,
    pub env: Vec<(&'static str, String)>,
}

/// 候选 BaseData 目录：环境变量 → exe 同级 → 上级 → 若干层父目录 → 常见安装位置。
pub fn base_data_candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(v) = std::env::var("SUJIAN_BASE_DATA") {
        if !v.trim().is_empty() {
            out.push(PathBuf::from(v));
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        let mut dir = exe.parent().map(|p| p.to_path_buf());
        let mut depth = 0;
        while let Some(d) = dir {
            out.push(d.join("BaseData"));
            out.push(d.join("运行版").join("BaseData"));
            out.push(d.join("SujianAI").join("BaseData"));
            if depth >= 3 {
                break;
            }
            dir = d.parent().map(|p| p.to_path_buf());
            depth += 1;
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        out.push(cwd.join("BaseData"));
        out.push(cwd.join("运行版").join("BaseData"));
    }
    out
}

/// 找一个真正可用的 BaseData（含 Whisper 或 CosyVoice 任一）
pub fn detect_base_data() -> Option<PathBuf> {
    for c in base_data_candidates() {
        if c.join("Whisper").join("service.py").is_file()
            || c.join("CosyVoice").join("cosyvoice2").join("service.py").is_file()
        {
            return Some(c);
        }
    }
    None
}

/// 端口是否有人在听
pub fn port_open(port: u16) -> bool {
    let addr: SocketAddr = ([127, 0, 0, 1], port).into();
    TcpStream::connect_timeout(&addr, Duration::from_millis(300)).is_ok()
}

pub fn whisper_spec(base: &Path) -> Option<ServiceSpec> {
    let dir = base.join("Whisper");
    let python = dir.join("python_whisper").join("python.exe");
    let script = dir.join("service.py");
    if python.is_file() && script.is_file() {
        Some(ServiceSpec {
            name: "whisper",
            port: 6020,
            python,
            script,
            workdir: dir,
            env: vec![("PYTHONIOENCODING", "utf-8".into())],
        })
    } else {
        None
    }
}

pub fn cosyvoice_spec(base: &Path) -> Option<ServiceSpec> {
    let root = base.join("CosyVoice");
    let py = root.join("python_cosyvoice").join("python.exe");
    let dir = root.join("cosyvoice2");
    let script = dir.join("service.py");
    if py.is_file() && script.is_file() {
        Some(ServiceSpec {
            name: "cosyvoice",
            port: 6010,
            python: py,
            script,
            workdir: dir,
            // 1050Ti / 4G 显存走半精度更稳；有更大显存也无副作用
            env: vec![
                ("PYTHONIOENCODING", "utf-8".into()),
                ("COSYVOICE_FP16", "1".into()),
            ],
        })
    } else {
        None
    }
}

/// SenseVoice 识别服务：复用 Whisper 目录下的 python（已装 sherpa-onnx），
/// 脚本与模型放在 `BaseData\SenseVoice\`，端口 6021，与 Whisper(:6020) 并存。
pub fn sensevoice_spec(base: &Path) -> Option<ServiceSpec> {
    let dir = base.join("SenseVoice");
    let script = dir.join("service.py");
    let model = dir.join("model").join("model.int8.onnx");
    // python 优先用 SonicVoice 自带，其次借用 Whisper 的那套（sherpa-onnx 装在那里）
    let py_own = dir.join("python").join("python.exe");
    let py_whisper = base.join("Whisper").join("python_whisper").join("python.exe");
    let python = if py_own.is_file() {
        py_own
    } else if py_whisper.is_file() {
        py_whisper
    } else {
        return None;
    };
    if script.is_file() && model.is_file() {
        Some(ServiceSpec {
            name: "sensevoice",
            port: 6021,
            python,
            script,
            workdir: dir,
            env: vec![
                ("PYTHONIOENCODING", "utf-8".into()),
                ("SENSEVOICE_PORT", "6021".into()),
            ],
        })
    } else {
        None
    }
}

/// 以隐藏窗口的方式拉起服务，stdout/stderr 落到日志文件
pub fn spawn(spec: &ServiceSpec, log_path: &Path) -> std::io::Result<Child> {
    if let Some(p) = log_path.parent() {
        let _ = std::fs::create_dir_all(p);
    }
    let mut out = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)?;
    let _ = writeln!(
        out,
        "\n===== {} 启动 {} {} =====",
        crate::timestamp(),
        spec.python.display(),
        spec.script.display()
    );
    let err = out.try_clone()?;

    let mut cmd = Command::new(&spec.python);
    cmd.arg(&spec.script)
        .current_dir(&spec.workdir)
        .stdin(Stdio::null())
        .stdout(Stdio::from(out))
        .stderr(Stdio::from(err));
    for (k, v) in &spec.env {
        cmd.env(k, v);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        cmd.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
    }
    cmd.spawn()
}

/// 等端口起来（模型预热可能要几十秒）
pub fn wait_port(port: u16, timeout: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if port_open(port) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    false
}

pub fn kill(pid: u32) {
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(not(windows))]
    {
        let _ = Command::new("kill").args(["-9", &pid.to_string()]).status();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn port_check_is_cheap_and_false_for_closed() {
        // 59999 基本不可能被占用
        assert!(!port_open(59999));
    }

    #[test]
    fn candidates_are_absolute() {
        for c in base_data_candidates() {
            assert!(c.is_absolute(), "{} 不是绝对路径", c.display());
        }
    }
}
