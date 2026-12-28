//! A program asked a question, held to a time for its answer.

use core::time::Duration;
use std::io::{self, Read};
use std::process::{Child, Command, Output, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::Instant;

/// Runs `command` to its end, its input empty, and gives what it wrote, as `Command::output` does, within `limit`.
///
/// A program that has not ended by then, or whose output something it started still holds open, is ended with what it
/// started: its process group on Unix, so a signal to the host's own group does not reach it meanwhile; on Windows its
/// process tree, while it lives.
///
/// # Errors
///
/// `TimedOut` when the limit passed, saying so; else what starting or waiting for the program said.
pub fn output_within(mut command: Command, limit: Duration) -> io::Result<Output> {
    let deadline = Instant::now() + limit;
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command.spawn()?;
    let answer = answer(&mut child, limit, deadline);
    if answer.is_err() {
        end(&mut child);
    }
    answer
}

/// What `from` says, to its end, read on a thread of its own: one left waiting holds nothing but its pipe.
fn read_apart(from: Option<impl Read + Send + 'static>) -> io::Result<Receiver<Vec<u8>>> {
    let (said, heard) = channel();
    std::thread::Builder::new()
        .name("cibucan question".to_string())
        .spawn(move || {
            let mut all = Vec::new();
            if let Some(mut from) = from {
                // What was read before a failure is what it said.
                let _ = from.read_to_end(&mut all);
            }
            let _ = said.send(all);
        })?;
    Ok(heard)
}

fn answer(child: &mut Child, limit: Duration, deadline: Instant) -> io::Result<Output> {
    let out = read_apart(child.stdout.take())?;
    let err = read_apart(child.stderr.take())?;
    let late = || {
        let why = format!("it had not ended after {limit:?}, and was ended with what it started");
        io::Error::new(io::ErrorKind::TimedOut, why)
    };
    let left = || deadline.saturating_duration_since(Instant::now());
    let stdout = out.recv_timeout(left()).map_err(|_| late())?;
    let stderr = err.recv_timeout(left()).map_err(|_| late())?;
    // Its output is closed: it ends at once, or not at all.
    let mut pause = Duration::from_micros(100);
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Output {
                status,
                stdout,
                stderr,
            });
        }
        if left().is_zero() {
            return Err(late());
        }
        std::thread::sleep(pause.min(left()));
        pause = (pause * 2).min(Duration::from_millis(10));
    }
}

/// Ends the program and what it started, and waits for the program.
fn end(child: &mut Child) {
    let pid = child.id();
    // Before the program is waited for, so its number is still its own. By the shell, whose own word `kill` is: the
    // program of that name is no part of a small system.
    #[cfg(unix)]
    let _ = Command::new("sh")
        .args(["-c", &format!("kill -s KILL -- -{pid}")])
        .output();
    #[cfg(windows)]
    let _ = Command::new("taskkill")
        .args(["/T", "/F", "/PID", &pid.to_string()])
        .output();
    #[cfg(not(any(unix, windows)))]
    let _ = pid;
    // Where that program is not there, the one started is ended at least.
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shell(script: &str) -> Command {
        #[cfg(windows)]
        let (program, flag) = ("cmd", "/C");
        #[cfg(not(windows))]
        let (program, flag) = ("sh", "-c");
        let mut command = Command::new(program);
        command.args([flag, script]);
        command
    }

    #[test]
    fn a_program_that_ends_gives_what_it_wrote_and_how_it_ended() {
        let said = output_within(
            shell("echo out&& echo err>&2&& exit 3"),
            Duration::from_secs(30),
        )
        .expect("it ends");
        assert_eq!(String::from_utf8_lossy(&said.stdout).trim(), "out");
        assert_eq!(String::from_utf8_lossy(&said.stderr).trim(), "err");
        assert_eq!(said.status.code(), Some(3));
    }

    #[cfg(windows)]
    #[test]
    fn a_program_that_does_not_end_is_ended_with_what_it_started() {
        cibucan::testing::within(60, || {
            let began = Instant::now();
            // The one it started holds its output open: the call returns only when that one is ended too.
            let failed = output_within(shell("ping -n 40 127.0.0.1"), Duration::from_secs(1))
                .expect_err("it does not end");
            assert_eq!(failed.kind(), io::ErrorKind::TimedOut, "{failed}");
            assert!(began.elapsed() < Duration::from_secs(20));
        });
    }

    /// Whether the process `pid` is gone within a few seconds: one ended is there until its parent has seen it, and in
    /// a container whose first program looks after no others it stays, a zombie.
    #[cfg(unix)]
    fn gone(pid: &str) -> bool {
        (0..500).any(|_| {
            std::thread::sleep(Duration::from_millis(10));
            let there = format!(
                "kill -0 {pid} 2>/dev/null && ! grep -q '^State:.*Z' /proc/{pid}/status 2>/dev/null"
            );
            !shell(&there).status().expect("a shell").success()
        })
    }

    #[cfg(unix)]
    #[test]
    fn a_program_that_does_not_end_is_ended_with_what_it_started() {
        cibucan::testing::within(60, || {
            // It waits for what it started; and it ends at once, leaving what it started to hold its output.
            for (case, then) in ["wait", "exit 0"].into_iter().enumerate() {
                let file = std::env::temp_dir()
                    .join(format!("cibucan-within-{}-{case}", std::process::id()));
                let script = format!("sleep 40 & echo $! > '{}'; {then}", file.display());
                let began = Instant::now();
                let failed = output_within(shell(&script), Duration::from_secs(1))
                    .expect_err("its output does not end");
                assert_eq!(failed.kind(), io::ErrorKind::TimedOut, "{then}: {failed}");
                assert!(began.elapsed() < Duration::from_secs(20), "{then}");
                let started = std::fs::read_to_string(&file).expect("what it started");
                let _ = std::fs::remove_file(&file);
                assert!(gone(started.trim()), "{then}: what it started lives on");
            }
        });
    }
}
