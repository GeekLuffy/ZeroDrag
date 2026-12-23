//! Read mono PCM16 from CPAL or the user's desktop sound server. No temporary files.
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

pub(super) const RATE: u32 = 16_000;

pub(super) struct Capture {
    child: Child,
    odd_byte: Option<u8>,
    last_audio: Instant,
}

impl Capture {
    pub(super) fn open() -> Result<Self, String> {
        let mut attempts = Vec::new();
        if let Ok(cmd) = crate::cpal_capture::command() {
            attempts.push(cmd);
        }
        for (name, args) in [
            (
                "/usr/bin/pw-record",
                &[
                    "--rate=16000",
                    "--channels=1",
                    "--format=s16",
                    "--latency=20ms",
                    "-",
                ][..],
            ),
            (
                "/usr/bin/parec",
                &[
                    "--raw",
                    "--rate=16000",
                    "--channels=1",
                    "--format=s16le",
                    "--latency-msec=20",
                ],
            ),
            (
                "/usr/bin/arecord",
                &[
                    "-q", "-t", "raw", "-f", "S16_LE", "-c", "1", "-r", "16000", "-D", "default",
                ],
            ),
        ] {
            let mut cmd = Command::new(name);
            cmd.args(args);
            attempts.push(cmd);
        }

        for mut cmd in attempts {
            if let Ok(child) = cmd
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
            {
                let mut capture = Self {
                    child,
                    odd_byte: None,
                    last_audio: Instant::now(),
                };
                if capture.ready(1100).unwrap_or(false) {
                    return Ok(capture);
                }
            }
        }
        Err("No microphone stream from CPAL, pw-record, parec or arecord. Check the input device and session audio permissions.".into())
    }

    fn ready(&mut self, ms: i32) -> io::Result<bool> {
        let mut fd = libc::pollfd {
            fd: self.child.stdout.as_ref().unwrap().as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: poll receives one live descriptor, owned until this borrow ends.
        if unsafe { libc::poll(&mut fd, 1, ms) } < 0 {
            return Err(io::Error::last_os_error());
        }
        if fd.revents & (libc::POLLERR | libc::POLLNVAL | libc::POLLHUP) != 0 {
            return Err(io::Error::other("microphone stream closed"));
        }
        Ok(fd.revents & libc::POLLIN != 0)
    }

    pub(super) fn read_available_mono_f32(&mut self) -> Result<Vec<f32>, String> {
        if !self.ready(0).map_err(|err| err.to_string())? {
            if self.last_audio.elapsed() > Duration::from_secs(3) {
                return Err("microphone stalled".into());
            }
            return Ok(Vec::new());
        }
        let mut buf = [0; 4096];
        let n = self
            .child
            .stdout
            .as_mut()
            .unwrap()
            .read(&mut buf)
            .map_err(|err| err.to_string())?;
        if n == 0 {
            return Err("end of microphone stream".into());
        }
        self.last_audio = Instant::now();
        Ok(decode(&buf[..n], &mut self.odd_byte))
    }

    pub(super) fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop();
    }
}

fn decode(bytes: &[u8], odd: &mut Option<u8>) -> Vec<f32> {
    let mut out = Vec::with_capacity(bytes.len().div_ceil(2));
    for &b in bytes {
        if let Some(lo) = odd.take() {
            out.push(f32::from(i16::from_le_bytes([lo, b])) / 32768.0);
        } else {
            *odd = Some(b);
        }
    }
    out
}

#[test]
fn split_pcm_packets_preserve_signed_samples() {
    let mut odd = None;
    assert_eq!(decode(&[0, 128, 0], &mut odd), [-1.0]);
    assert_eq!(decode(&[64, 0, 0], &mut odd), [0.5, 0.0]);
    assert!(odd.is_none());
}
