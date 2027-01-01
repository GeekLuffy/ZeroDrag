use async_trait::async_trait;
use bytes::Bytes;
use std::sync::Mutex;
use zerodrag_core::{CapturedFrame, ScreenSource};

pub fn apply_and_verify_capture_exclusion(_hwnd_raw: isize) -> bool {
    false
}

/// Capture the virtual desktop in the same coordinate system as accessibility.
#[derive(Default)]
pub struct DxgiScreenCapture {
    output_index: u32,
    excluded_apps: Vec<String>,
    excluded: Vec<[i32; 4]>,
    passwords: Mutex<Option<Vec<[i32; 4]>>>,
    private: bool,
    watch: Option<[i32; 4]>,
    previous: Option<[u8; 256]>,
    last_jpeg_hash: Option<u64>,
    progress: Option<bool>,
}

impl DxgiScreenCapture {
    pub fn new(output_index: u32) -> Self {
        Self {
            output_index,
            ..Self::default()
        }
    }
    pub fn with_private_capture(mut self, enabled: bool) -> Self {
        self.private = enabled;
        self
    }
    pub fn with_excluded_apps(mut self, apps: Vec<String>) -> Self {
        self.excluded_apps = apps;
        self
    }

    fn request(&self) -> Result<Vec<u8>, String> {
        if self.output_index != 0 {
            return Err("Linux capture supports the virtual desktop only".into());
        }
        let passwords = self
            .passwords
            .lock()
            .map_err(|_| "Missing password bounds")?
            .take()
            .ok_or("Missing AT-SPI privacy preflight")?;
        serde_json::to_vec(&serde_json::json!({
            "passwords": passwords,
            "excluded": self.excluded,
            "private": self.private,
            "watch": self.watch,
        }))
        .map_err(|e| e.to_string())
    }
}

#[async_trait]
impl ScreenSource for DxgiScreenCapture {
    async fn next_frame(&mut self) -> Result<Option<CapturedFrame>, String> {
        let request = self.request()?;
        let data =
            tokio::task::spawn_blocking(move || super::uia::desktop("capture", "", &request))
                .await
                .map_err(|e| e.to_string())??;
        let mut data = Bytes::from(data);
        if data.len() < 268 || !data[264..].starts_with(&[255, 216]) || !data.ends_with(&[255, 217])
        {
            return Err("Invalid Linux capture response".into());
        }
        let header = data.split_to(264);
        let width = u32::from_le_bytes(header[..4].try_into().unwrap());
        let height = u32::from_le_bytes(header[4..8].try_into().unwrap());
        let sample: [u8; 256] = header[8..].try_into().unwrap();
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for b in data.iter().step_by(17) {
            hash ^= u64::from(*b);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        let prev_hash = self.last_jpeg_hash.replace(hash);
        self.progress = self
            .previous
            .replace(sample)
            .map(|old| old.iter().zip(sample).any(|(a, b)| a.abs_diff(b) > 6))
            .or_else(|| prev_hash.map(|old| old != hash));
        Ok(Some(CapturedFrame {
            origin: [0, 0],
            width,
            height,
            jpeg_bytes: data,
            secure_desktop_active: false,
        }))
    }
    fn requires_privacy_preflight(&self) -> bool {
        true
    }
    fn excluded_apps(&self) -> &[String] {
        &self.excluded_apps
    }
    fn private_capture(&self) -> bool {
        self.private
    }
    fn set_excluded_rects(&mut self, rects: Vec<[i32; 4]>) {
        self.excluded = rects;
    }
    fn set_password_rects(&self, rects: Vec<[i32; 4]>) {
        if let Ok(mut current) = self.passwords.lock() {
            *current = Some(rects);
        }
    }
    fn watch_progress(&mut self, bounds: Option<[i32; 4]>) {
        let next = match (self.watch, bounds) {
            (Some(a), Some(b)) => Some([
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]),
            (None, Some(b)) => Some(b),
            (_, None) => None,
        };
        if self.watch != next {
            self.watch = next;
        }
    }
    fn take_progress(&mut self) -> Option<bool> {
        self.progress.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn linux_capture_requires_fresh_password_masks() {
        let mut source = DxgiScreenCapture::new(0).with_private_capture(true);
        source.set_password_rects(vec![[0, 1, 2, 3]]);
        source.set_excluded_rects(vec![[4, 5, 6, 7]]);
        let request: serde_json::Value =
            serde_json::from_slice(&source.request().unwrap()).unwrap();
        assert_eq!(request["passwords"][0][0], 0);
        assert_eq!(request["excluded"][0][0], 4);
        assert_eq!(request["private"], true);
        assert!(source.request().is_err());
    }
}
