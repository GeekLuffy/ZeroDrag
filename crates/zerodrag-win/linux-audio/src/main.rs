//! Single-purpose Linux microphone worker. stdout is exclusively mono s16le.
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, SampleFormat, Stream, StreamConfig};
use std::io::{self, Write};

fn open<T: cpal::SizedSample + Copy + 'static>(
    device: &Device,
    config: &StreamConfig,
    convert: fn(T) -> f32,
) -> Result<Stream, cpal::BuildStreamError> {
    let channels = usize::from(config.channels);
    let rate = config.sample_rate.0;
    let mut phase = 0;
    let mut bytes = Vec::new();
    let mut sum = 0.0;
    let mut count = 0;
    device.build_input_stream(
        config,
        move |data: &[T], _| {
            bytes.clear();
            for frame in data.chunks_exact(channels) {
                sum += frame.iter().copied().map(convert).sum::<f32>() / channels as f32;
                count += 1;
                phase += 16000;
                if phase >= rate {
                    let sample = ((sum / count as f32).clamp(-1.0, 1.0) * 32767.0) as i16;
                    while phase >= rate {
                        phase -= rate;
                        bytes.extend_from_slice(&sample.to_le_bytes());
                    }
                    sum = 0.0;
                    count = 0;
                }
            }
            let mut out = io::stdout().lock();
            if out.write_all(&bytes).and_then(|_| out.flush()).is_err() {
                std::process::exit(0);
            }
        },
        |err| {
            eprintln!("CPAL input error: {err}");
            std::process::exit(1);
        },
        None,
    )
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let device = cpal::default_host()
        .default_input_device()
        .ok_or("No default input device")?;
    let supported = device.default_input_config()?;
    let cfg = supported.config();
    if cfg.channels == 0 || cfg.sample_rate.0 == 0 {
        return Err("Invalid input format".into());
    }
    let stream = match supported.sample_format() {
        SampleFormat::F32 => open(&device, &cfg, |x: f32| x),
        SampleFormat::I16 => open(&device, &cfg, |x: i16| x as f32 / 32768.0),
        SampleFormat::U16 => open(&device, &cfg, |x: u16| x as f32 / 32768.0 - 1.0),
        SampleFormat::I32 => open(&device, &cfg, |x: i32| x as f32 / 2147483648.0),
        _ => return Err("Unsupported microphone format".into()),
    }?;
    stream.play()?;
    loop {
        std::thread::park();
    }
}
