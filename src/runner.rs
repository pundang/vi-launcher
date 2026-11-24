//! Runs one runtime process and collects what it prints.

use std::io::{BufRead, BufReader, Read};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

use crate::backend::Launch;

/// Lines kept for the log view; older ones are dropped.
const MAX_LINES: usize = 20_000;

#[derive(Default)]
struct Shared {
    lines: Vec<String>,
    /// Lines dropped from the front so far (lets the view keep its place).
    dropped: usize,
}

pub struct Running {
    child: Child,
    shared: Arc<Mutex<Shared>>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Exit {
    Code(i32),
    /// Ended by a signal or killed.
    Killed,
}

impl Running {
    pub fn start(launch: &Launch) -> std::io::Result<Running> {
        let mut cmd = Command::new(&launch.program);
        cmd.args(&launch.args)
            .envs(launch.env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(cwd) = &launch.cwd {
            cmd.current_dir(cwd);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // no console window flashing up; the output comes to our log
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = cmd.spawn()?;
        let shared = Arc::new(Mutex::new(Shared::default()));
        if let Some(out) = child.stdout.take() {
            pump(out, shared.clone());
        }
        if let Some(err) = child.stderr.take() {
            pump(err, shared.clone());
        }
        Ok(Running { child, shared })
    }

    /// New lines since `seen` (a count of all lines ever received).
    pub fn lines_since(&self, seen: usize) -> (Vec<String>, usize) {
        let s = self.shared.lock().unwrap();
        let total = s.dropped + s.lines.len();
        let from = seen.saturating_sub(s.dropped).min(s.lines.len());
        (s.lines[from..].to_vec(), total)
    }

    pub fn try_exit(&mut self) -> Option<Exit> {
        match self.child.try_wait() {
            Ok(Some(status)) => Some(status.code().map_or(Exit::Killed, Exit::Code)),
            Ok(None) => None,
            Err(_) => Some(Exit::Killed),
        }
    }

    pub fn kill(&mut self) {
        let _ = self.child.kill();
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        // closing the launcher should not leave a half-visible game behind
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
        }
    }
}

fn pump(stream: impl Read + Send + 'static, shared: Arc<Mutex<Shared>>) {
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stream);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match reader.read_until(b'\n', &mut buf) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    // the runtimes print UTF-8, but a title may not
                    let line = String::from_utf8_lossy(&buf);
                    let line = line.trim_end_matches(['\r', '\n']);
                    let mut s = shared.lock().unwrap();
                    s.lines.push(line.to_owned());
                    if s.lines.len() > MAX_LINES {
                        let extra = s.lines.len() - MAX_LINES;
                        s.lines.drain(..extra);
                        s.dropped += extra;
                    }
                }
            }
        }
    });
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn captures_output_and_exit() {
        let launch = Launch {
            program: "sh".into(),
            args: vec!["-c".into(), "echo one; echo two >&2; exit 3".into()],
            env: vec![],
            cwd: None,
        };
        let mut r = Running::start(&launch).unwrap();
        let exit = loop {
            if let Some(e) = r.try_exit() {
                break e;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        assert_eq!(exit, Exit::Code(3));
        std::thread::sleep(std::time::Duration::from_millis(50));
        let (mut lines, total) = r.lines_since(0);
        lines.sort();
        assert_eq!(lines, vec!["one", "two"]);
        assert_eq!(r.lines_since(total).0.len(), 0);
    }
}
