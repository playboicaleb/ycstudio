//! Chrome's own pipe: what it is asked goes in its descriptor 3 and what it says comes out of 4, each a JSON ended by a
//! zero.

use std::fs::File;
use std::io::{BufRead, BufReader, Error, Result, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

pub struct Pipe {
    child: Child,
    to: File,
    version: String,
}

fn pair() -> Result<(OwnedFd, OwnedFd)> {
    let mut ends = [0; 2];
    if unsafe { libc::pipe(ends.as_mut_ptr()) } != 0 {
        return Err(Error::last_os_error());
    }
    for end in ends {
        unsafe { libc::fcntl(end, libc::F_SETFD, libc::FD_CLOEXEC) };
    }
    Ok(unsafe { (OwnedFd::from_raw_fd(ends[0]), OwnedFd::from_raw_fd(ends[1])) })
}

/// "Google Chrome 143.0.7499.170" is 143.0.7499.170.
fn version(chrome: &Path) -> String {
    let said = Command::new(chrome).arg("--version").output();
    let said = said.map(|s| String::from_utf8_lossy(&s.stdout).into_owned());
    (said.unwrap_or_default().split_whitespace())
        .find(|w| w.starts_with(|c: char| c.is_ascii_digit()))
        .unwrap_or("140.0.0.0")
        .to_owned()
}

impl Pipe {
    /// `heard` takes each thing it says, and `None` when it ends.
    pub fn open(
        chrome: &Path,
        args: &[String],
        heard: impl Fn(Option<Value>) -> bool + Send + 'static,
    ) -> Result<Self> {
        let version = version(chrome);
        let (asks, to) = pair()?;
        let (from, says) = pair()?;
        let (read, write) = (asks.as_raw_fd(), says.as_raw_fd());
        let mut command = Command::new(chrome);
        command
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        unsafe {
            command.pre_exec(move || {
                // Little of the processor beside what is used at the Mac.
                libc::setpriority(libc::PRIO_PROCESS, 0, 5);
                // Out of the way first: either may be 3 or 4 itself.
                let (read, write) = (
                    libc::fcntl(read, libc::F_DUPFD, 10),
                    libc::fcntl(write, libc::F_DUPFD, 10),
                );
                if read < 0 || write < 0 || libc::dup2(read, 3) < 0 || libc::dup2(write, 4) < 0 {
                    return Err(Error::last_os_error());
                }
                libc::close(read);
                libc::close(write);
                Ok(())
            });
        }
        let child = command.spawn()?;
        drop((asks, says));
        std::thread::spawn(move || {
            let mut from = BufReader::new(File::from(from));
            let mut said = Vec::new();
            loop {
                said.clear();
                match from.read_until(0, &mut said) {
                    Ok(0) | Err(_) => {
                        heard(None);
                        return;
                    }
                    Ok(_) => {
                        said.pop();
                        if let Ok(said) = serde_json::from_slice(&said)
                            && !heard(Some(said))
                        {
                            return;
                        }
                    }
                }
            }
        });
        Ok(Self {
            child,
            to: File::from(to),
            version,
        })
    }

    pub fn send(&mut self, ask: &Value) {
        let mut bytes = ask.to_string().into_bytes();
        bytes.push(0);
        let _ = self.to.write_all(&bytes);
    }

    pub fn version(&self) -> &str {
        &self.version
    }

    /// What the Chrome of a Mac with this version calls itself.
    pub fn agent(&self) -> String {
        let whole = self.version.split('.').next().unwrap_or_default();
        format!(
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{whole}.0.0.0 Safari/537.36"
        )
    }

    /// Once it was asked to close.
    pub fn end(&mut self) {
        let since = Instant::now();
        while since.elapsed() < Duration::from_secs(4) {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Pipe {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
