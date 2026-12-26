//! Running external commands with their output streamed to whichever interface is active.
use anyhow::{Context, Result, bail};
use std::ffi::OsStr;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};
use std::sync::Arc;

pub type Sink = Arc<dyn Fn(String) + Send + Sync>;

#[derive(Clone)]
pub struct Runner {
    pub sink: Sink,
    /// `sudo` in a terminal, `pkexec` where there is no terminal to type a password into. See `run_root`.
    pub elevate: &'static str,
}

impl Runner {
    pub fn log(&self, line: impl Into<String>) {
        (self.sink)(line.into());
    }

    pub fn run<S: AsRef<OsStr>>(&self, program: &str, args: &[S]) -> Result<()> {
        self.run_with_input(program, args, None)
    }

    pub fn run_root<S: AsRef<OsStr>>(&self, program: &str, args: &[S]) -> Result<()> {
        // `pkexec` has rules of its own and asks also those whom sudo lets in without a password.
        let (elevate, option) = elevation(self.elevate, || capture("sudo", &["-n", "true"]).is_ok());
        let mut all: Vec<&OsStr> = option.into_iter().chain([program]).map(OsStr::new).collect();
        all.extend(args.iter().map(AsRef::as_ref));
        self.run(elevate, &all)
    }

    pub fn run_with_input<S: AsRef<OsStr>>(&self, program: &str, args: &[S], input: Option<&str>) -> Result<()> {
        let shown: Vec<_> = args.iter().map(|a| a.as_ref().to_string_lossy()).collect();
        self.log(format!("$ {program} {}", shown.join(" ")));
        let mut child = Command::new(program)
            .args(args)
            .env("MINIKUBE_IN_STYLE", "false")
            .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("cannot start {program}"))?;
        let (out, err) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
        std::thread::scope(|s| {
            s.spawn(|| self.stream(out));
            s.spawn(|| self.stream(err));
            if let (Some(mut stdin), Some(text)) = (child.stdin.take(), input) {
                // A child that exits early closes the pipe; its exit status is the real error.
                let _ = stdin.write_all(text.as_bytes());
            }
        });
        let status = child.wait()?;
        if !status.success() {
            bail!("{program} failed ({status})");
        }
        Ok(())
    }

    fn stream(&self, src: impl Read) {
        let mut src = BufReader::new(src);
        let mut buf = vec![];
        while matches!(src.read_until(b'\n', &mut buf), Ok(n) if n > 0) {
            let line = String::from_utf8_lossy(&buf);
            // Progress bars redraw with \r: keep only the final state.
            self.log(line.trim_end().rsplit('\r').next().unwrap_or_default());
            buf.clear();
        }
    }
}

/// The program that gives root rights, and its option.
fn elevation(wanted: &'static str, sudo_is_free: impl Fn() -> bool) -> (&'static str, Option<&'static str>) {
    if wanted == "pkexec" && sudo_is_free() { ("sudo", Some("-n")) } else { (wanted, None) }
}

/// Quietly runs a command and returns its stdout.
pub fn capture<S: AsRef<OsStr>>(program: &str, args: &[S]) -> Result<String> {
    let out = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .with_context(|| format!("cannot start {program}"))?;
    if !out.status.success() {
        bail!("{program} failed ({}): {}", out.status, String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn no_password_dialog_when_sudo_needs_none() {
        assert_eq!(elevation("pkexec", || true), ("sudo", Some("-n")));
        assert_eq!(elevation("pkexec", || false), ("pkexec", None));
        assert_eq!(elevation("sudo", || true), ("sudo", None));
    }

    #[test]
    fn streams_output_and_reports_failure() {
        let lines = Arc::new(Mutex::new(vec![]));
        let seen = lines.clone();
        let r = Runner { sink: Arc::new(move |l| seen.lock().unwrap().push(l)), elevate: "false" };
        r.run_with_input("cat", &["-"], Some("10%\r100%\nend")).unwrap();
        assert_eq!(*lines.lock().unwrap(), ["$ cat -", "100%", "end"]);
        assert!(r.run("sh", &["-c", "exit 3"]).unwrap_err().to_string().contains("3"));
        assert!(r.run::<&str>("mkctl-no-such-program", &[]).is_err());
    }
}
