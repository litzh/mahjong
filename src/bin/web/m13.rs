//! 仅从启动环境读取模型目录。一个进程服务本机所有牌局，不向客户端传递模型输入。
use serde_json::Value;
use std::{
    io::{self, BufRead, BufReader, Write},
    path::Path,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
};

pub struct Model {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Model {
    pub fn start(root: &Path) -> io::Result<Self> {
        let mut child = Command::new("uv")
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .args([
                "run",
                "--no-project",
                "--offline",
                "--python",
                "3.12",
                "--with",
                "torch==2.15.0",
                "--with",
                "numpy==2.5.4",
                "python",
                "-Bu",
                "training/m13_web.py",
            ])
            .arg(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut model = Self {
            input: child.stdin.take().unwrap(),
            output: BufReader::new(child.stdout.take().unwrap()),
            child,
        };
        let mut line = String::new();
        model.output.read_line(&mut line)?;
        if line.trim() != "M13-A" {
            return Err(io::Error::other("M13-A 加载失败，请检查外接盘和模型版本"));
        }
        Ok(model)
    }

    pub fn choose(&mut self, request: Value) -> io::Result<(usize, bool)> {
        serde_json::to_writer(&mut self.input, &request)?;
        self.input.write_all(b"\n")?;
        self.input.flush()?;
        let mut line = String::new();
        self.output.read_line(&mut line)?;
        Ok(serde_json::from_str(&line)?)
    }
}

impl Drop for Model {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
