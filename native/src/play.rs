//! Plays a sound file by itself, without a web page: the chat draws the sound as it is, so it has to know every sample of it.
use anyhow::{Result, anyhow, bail};
use cpal::{SampleFormat, traits::{DeviceTrait, HostTrait, StreamTrait}};
use std::{path::Path, sync::{Arc, atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed}, mpsc}, time::{Duration, Instant}};
use symphonia::core::{codecs::audio::AudioDecoderOptions, errors::Error, formats::{FormatOptions, TrackType, probe::Hint}, io::MediaSourceStream, meta::MetadataOptions};

/// Longer ones are played by the web page, which does not hold the whole sound in memory.
const LONGEST: usize = 15 * 60;
/// A sound, ready to play: left and right.
pub struct Tape { pub rate: u32, pub data: Vec<[i16; 2]> }
impl Tape { pub fn secs(&self) -> f32 { self.data.len() as f32 / self.rate.max(1) as f32 } }
pub fn read(file: &Path) -> Result<Tape> {
    let mut hint = Hint::new(); if let Some(e) = file.extension().and_then(|e| e.to_str()) { hint.with_extension(e); }
    let from = MediaSourceStream::new(Box::new(std::fs::File::open(file)?), Default::default()); let mut format = symphonia::default::get_probe().probe(&hint, from, FormatOptions::default(), MetadataOptions::default())?;
    let track = format.default_track(TrackType::Audio).ok_or_else(|| anyhow!("no sound in it"))?; let id = track.id; let kind = track.codec_params.as_ref().and_then(|p| p.audio()).ok_or_else(|| anyhow!("an unknown kind of sound"))?;
    let mut decoder = symphonia::default::get_codecs().make_audio_decoder(kind, &AudioDecoderOptions::default())?; let (mut out, mut part, mut rate) = (Tape { rate: 0, data: vec![] }, Vec::<f32>::new(), 0);
    let whole = |v: f32| (v.clamp(-1., 1.) * 32767.) as i16;
    // A file that is cut off at its end still plays up to there.
    while let Ok(Some(p)) = format.next_packet() {
        if p.track_id != id { continue }
        match decoder.decode(&p) {
            Ok(b) => { let (n, r) = (b.spec().channels().count().max(1), b.spec().rate()); if rate == 0 { rate = r; } if r != rate { bail!("its speed changes on the way") } part.resize(b.samples_interleaved(), 0.); b.copy_to_slice_interleaved(&mut part); out.data.extend(part.chunks_exact(n).map(|c| if n == 1 { [whole(c[0]); 2] } else { [whole(c[0]), whole(c[1])] })); }
            Err(Error::DecodeError(_)) => {} Err(_) => break,
        }
        if out.data.len() > LONGEST * rate.max(1) as usize { bail!("too long") }
    }
    if rate == 0 || out.data.is_empty() { bail!("no sound in it") } out.rate = rate; Ok(out)
}

/// So many slices are kept of a sound to draw it.
pub const SLICES: usize = 1200;
/// How a sound looks: how loud each slice is (0 to 1), and how much of what is said has been said at its end. A pause says nothing.
pub struct Shape { pub loud: Vec<f32>, pub said: Vec<f32>, pub secs: f32 }
impl Shape {
    pub fn of(t: &Tape) -> Self {
        let n = t.data.len(); let raw: Vec<f32> = (0..SLICES).map(|i| { let (a, b) = (i * n / SLICES, ((i + 1) * n / SLICES).max(i * n / SLICES + 1).min(n)); let part = &t.data[a.min(n - 1)..b]; (part.iter().map(|s| { let v = (s[0] as f32 + s[1] as f32) / 65536.; v * v }).sum::<f32>() / part.len() as f32).sqrt() }).collect();
        // Measured against its own loud parts, so a quiet recording fills the height too; one click does not make the rest small.
        let mut order = raw.clone(); order.sort_by(f32::total_cmp); let top = order[SLICES * 97 / 100].max(0.002); let loud: Vec<f32> = raw.iter().map(|v| (v / top).min(1.).powf(0.75)).collect();
        let mut sum = 0.; let mut said: Vec<f32> = loud.iter().map(|v| { if *v > 0.14 { sum += 0.5 + 0.5 * v; } sum }).collect(); if sum > 0. { for v in &mut said { *v /= sum; } } Self { loud, said, secs: t.secs() }
    }
    /// How loud the sound is between two moments (0 to 1 of its length).
    pub fn between(&self, a: f32, b: f32) -> f32 { let at = |x: f32| ((x * SLICES as f32) as usize).min(SLICES - 1); let (a, b) = (at(a), at(b)); self.loud[a..=b.max(a)].iter().copied().fold(0., f32::max) }
    pub fn said(&self, x: f32) -> f32 { if x <= 0. { 0. } else { self.said[((x * SLICES as f32) as usize).min(SLICES - 1)] } }
}

struct Now { /* the frame that is played next, as the bits of an f64 */ at: AtomicU64, /* where to go on instead */ jump: AtomicU64, on: AtomicBool, broken: AtomicBool, loud: AtomicU32 }
const STAY: u64 = u64::MAX;
/// One sound at the speakers. Its thread ends with it; a new pair of speakers or a headset takes over where the old one stopped.
pub struct Player { tape: Arc<Tape>, now: Arc<Now>, wake: mpsc::Sender<()> }
impl Player {
    pub fn new(tape: Arc<Tape>, at: f32) -> Self {
        let now = Arc::new(Now { at: AtomicU64::new((at.clamp(0., 1.) as f64 * tape.data.len() as f64).to_bits()), jump: AtomicU64::new(STAY), on: AtomicBool::new(true), broken: AtomicBool::new(false), loud: AtomicU32::new(0) }); let (wake, woken) = mpsc::channel(); let (t, n) = (tape.clone(), now.clone());
        std::thread::spawn(move || {
            let name = |d: &cpal::Device| d.description().ok().map(|d| d.name().to_string()); let (mut stream, mut on, mut quiet): (Option<cpal::Stream>, Option<String>, Option<Instant>) = (None, None, None);
            loop {
                if n.on.load(Relaxed) {
                    quiet = None; let device = cpal::default_host().default_output_device(); let is = device.as_ref().and_then(name);
                    if stream.is_none() || is != on || n.broken.swap(false, Relaxed) { drop(stream.take()); stream = device.and_then(|d| open(&d, &t, &n).ok()); on = is; if stream.is_none() { n.on.store(false, Relaxed); } }
                } else if quiet.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(2) { stream = None; }
                match woken.recv_timeout(Duration::from_millis(500)) { Err(mpsc::RecvTimeoutError::Disconnected) => return, _ => while woken.try_recv().is_ok() {} }
            }
        });
        Self { tape, now, wake }
    }
    pub fn on(&self) -> bool { self.now.on.load(Relaxed) }
    pub fn at(&self) -> f32 { let j = self.now.jump.load(Relaxed); let x = f64::from_bits(if j == STAY { self.now.at.load(Relaxed) } else { j }); (x / self.tape.data.len() as f64).clamp(0., 1.) as f32 }
    pub fn play(&self) { if self.at() >= 0.999 { self.seek(0.); } self.now.on.store(true, Relaxed); let _ = self.wake.send(()); }
    pub fn pause(&self) { self.now.on.store(false, Relaxed); }
    pub fn seek(&self, x: f32) { self.now.jump.store((x.clamp(0., 1.) as f64 * self.tape.data.len() as f64).to_bits(), Relaxed); }
    /// How loud it is at this moment.
    pub fn loud(&self) -> f32 { if self.on() { f32::from_bits(self.now.loud.load(Relaxed)) } else { 0. } }
}
/// Hands out the frames of a sound at the speed of the speakers. It never starts or stops with a click: the sound swells and fades within 12 ms.
struct Reel { tape: Arc<Tape>, now: Arc<Now>, step: f64, fade: f32, gain: f32 }
impl Reel {
    fn next(&mut self) -> [f32; 2] {
        let n = &self.now; let jump = n.jump.load(Relaxed); let want = n.on.load(Relaxed) && jump == STAY; self.gain = if want { (self.gain + self.fade).min(1.) } else { (self.gain - self.fade).max(0.) };
        if self.gain <= 0. { if jump != STAY { n.at.store(jump, Relaxed); let _ = n.jump.compare_exchange(jump, STAY, Relaxed, Relaxed); } return [0.; 2] }
        let at = f64::from_bits(n.at.load(Relaxed)); let i = at as usize; let d = &self.tape.data; if i >= d.len() { n.on.store(false, Relaxed); self.gain = 0.; return [0.; 2] }
        n.at.store((at + self.step).to_bits(), Relaxed); let (a, b, k) = (d[i], d[(i + 1).min(d.len() - 1)], (at - i as f64) as f32); std::array::from_fn(|c| (a[c] as f32 + (b[c] as f32 - a[c] as f32) * k) / 32768. * self.gain)
    }
    fn fill<S>(&mut self, out: &mut [S], ch: usize, to: impl Fn(f32) -> S) where S: Copy {
        let mut sum = 0.; let n = (out.len() / ch).max(1); for f in out.chunks_mut(ch) { let s = self.next(); let mid = (s[0] + s[1]) / 2.; sum += mid * mid; for (c, v) in f.iter_mut().enumerate() { *v = to(match (ch, c) { (1, _) => mid, (_, 0 | 1) => s[c], _ => 0. }); } } self.now.loud.store((sum / n as f32).sqrt().to_bits(), Relaxed);
    }
}
fn open(d: &cpal::Device, tape: &Arc<Tape>, now: &Arc<Now>) -> Result<cpal::Stream> {
    let found = d.default_output_config()?; let format = found.sample_format(); let config: cpal::StreamConfig = found.into(); let ch = config.channels.max(1) as usize; let rate = config.sample_rate as f64;
    let mut reel = Reel { tape: tape.clone(), now: now.clone(), step: tape.rate as f64 / rate, fade: (1. / (0.012 * rate)) as f32, gain: 0. }; let n = now.clone(); let fail = move |e: cpal::Error| if !matches!(e.kind(), cpal::ErrorKind::Xrun) { n.broken.store(true, Relaxed); };
    let stream = match format {
        SampleFormat::F32 => d.build_output_stream(config, move |o: &mut [f32], _: &_| reel.fill(o, ch, |v| v), fail, None)?,
        SampleFormat::I16 => d.build_output_stream(config, move |o: &mut [i16], _: &_| reel.fill(o, ch, |v| (v.clamp(-1., 1.) * 32767.) as i16), fail, None)?,
        SampleFormat::I32 => d.build_output_stream(config, move |o: &mut [i32], _: &_| reel.fill(o, ch, |v| (v.clamp(-1., 1.) as f64 * 2147483647.) as i32), fail, None)?,
        f => bail!("sound format {f}"),
    };
    stream.play()?; Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tone(secs: f32, loud: impl Fn(f32) -> f32) -> Tape { let rate = 8000; Tape { rate, data: (0..(secs * rate as f32) as usize).map(|i| { let s = i as f32 / rate as f32; [((s * 440. * std::f32::consts::TAU).sin() * loud(s) * 32767.) as i16; 2] }).collect() } }
    #[test] fn a_sound_file_is_read_and_drawn_as_it_is() {
        let t = tone(2., |s| if s < 1. { 0. } else { 0.3 }); let f = std::env::temp_dir().join(format!("dispatch-play-{}.wav", std::process::id())); let n = t.data.len() as u32 * 4; let mut b = vec![]; b.extend(b"RIFF"); b.extend((36 + n).to_le_bytes()); b.extend(b"WAVEfmt "); b.extend(16u32.to_le_bytes()); b.extend([1, 0, 2, 0]); b.extend(8000u32.to_le_bytes()); b.extend(32000u32.to_le_bytes()); b.extend([4, 0, 16, 0]); b.extend(b"data"); b.extend(n.to_le_bytes()); for s in &t.data { b.extend(s[0].to_le_bytes()); b.extend(s[1].to_le_bytes()); }
        std::fs::write(&f, b).unwrap(); let r = read(&f); let _ = std::fs::remove_file(&f); let r = r.unwrap(); assert_eq!((r.rate, r.data.len()), (8000, 16000)); let s = Shape::of(&r); assert!((s.secs - 2.).abs() < 0.01); assert!(s.between(0., 0.45) < 0.05 && s.between(0.6, 0.9) > 0.9); assert!(s.said(0.45) == 0. && (s.said(0.75) - 0.5).abs() < 0.05 && s.said(1.) > 0.99);
        assert!(read(Path::new("Cargo.toml")).is_err());
    }
    #[test] fn it_plays_to_its_end_and_goes_where_it_is_told() {
        let tape = Arc::new(tone(1., |_| 0.5)); let now = Arc::new(Now { at: AtomicU64::new(0f64.to_bits()), jump: AtomicU64::new(STAY), on: AtomicBool::new(true), broken: AtomicBool::new(false), loud: AtomicU32::new(0) }); let mut r = Reel { tape, now: now.clone(), step: 0.5, fade: 0.01, gain: 0. }; let at = || f64::from_bits(now.at.load(Relaxed));
        let mut o = [0f32; 2000]; r.fill(&mut o, 2, |v| v); assert!((at() - 500.).abs() < 1.); assert!(o[0].abs() < 0.02 && f32::from_bits(now.loud.load(Relaxed)) > 0.2);
        now.jump.store(7900f64.to_bits(), Relaxed); r.fill(&mut o, 2, |v| v); assert_eq!(now.jump.load(Relaxed), STAY); assert!(!now.on.load(Relaxed), "it stops at its end"); assert!(at() >= 7999.); r.fill(&mut o, 2, |v| v); assert!(o.iter().all(|v| *v == 0.));
    }
}
