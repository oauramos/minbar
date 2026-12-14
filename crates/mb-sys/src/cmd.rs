//! Running the few tools that stay (clicks, tailscale, the SSID): with a
//! deadline, so a wedged tool never holds a daemon thread for good.

use std::io::{self, Read};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// stdout of `program args…` if it ran (any exit status: some tools print
/// what we need and exit non-zero), None when it could not start or ran past
/// `timeout` (then it is killed).
pub fn output(program: &str, args: &[&str], timeout: Duration) -> Option<Vec<u8>> {
    run(program, args, timeout).map(|(_, out)| out)
}

/// Run to completion; Ok when it exited 0.
pub fn status<S: AsRef<str>>(program: &str, args: &[S]) -> io::Result<()> {
    let args: Vec<&str> = args.iter().map(|a| a.as_ref()).collect();
    match run(program, &args, Duration::from_secs(30)) {
        Some((true, _)) => Ok(()),
        Some((false, _)) => Err(io::Error::other(format!("{program} failed"))),
        None => Err(io::Error::other(format!("{program} did not run"))),
    }
}

/// Run to completion within `timeout`, `env` added to ours; Ok when it
/// exited 0 (a VM manager's stop or start takes a while).
pub fn status_env(
    program: &str,
    args: &[&str],
    env: &[(String, String)],
    timeout: Duration,
) -> io::Result<()> {
    match run_env(program, args, env, timeout) {
        Some((true, _)) => Ok(()),
        Some((false, _)) => Err(io::Error::other(format!("{program} failed"))),
        None => Err(io::Error::other(format!(
            "{program} did not run or took too long"
        ))),
    }
}

fn run(program: &str, args: &[&str], timeout: Duration) -> Option<(bool, Vec<u8>)> {
    run_env(program, args, &[], timeout)
}

fn run_env(
    program: &str,
    args: &[&str],
    env: &[(String, String)],
    timeout: Duration,
) -> Option<(bool, Vec<u8>)> {
    let mut child = Command::new(program)
        .args(args)
        .envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    // Read on a thread: a tool that fills the pipe would otherwise never exit.
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        buf
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let out = reader.join().unwrap_or_default();
    status.map(|st| (st.success(), out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_and_times_out() {
        assert_eq!(
            output("/bin/echo", &["hi"], Duration::from_secs(5)).as_deref(),
            Some(&b"hi\n"[..])
        );
        assert_eq!(
            output("/bin/sleep", &["5"], Duration::from_millis(100)),
            None
        );
        assert_eq!(output("/no/such/tool", &[], Duration::from_secs(1)), None);
        assert!(status("/usr/bin/true", &[] as &[&str]).is_ok());
        assert!(status("/usr/bin/false", &[] as &[&str]).is_err());
    }
}
