//! cargo run --release -p bia-speech --example phonon-check -- <phonon dir> [lang] [text]
//! PHONON_SPEAKER=<voice .safetensors> speaks with that speaker; PHONON_WAV=<out.wav> saves it.
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let dir = a.first().expect("phonon dir");
    let lang = a.get(1).cloned().unwrap_or_else(|| "en".into());
    let text = a.get(2).cloned().unwrap_or_else(|| {
        "Tomorrow in Madrid it will be sunny and mild, around eighteen degrees.".into()
    });
    let v = bia_speech::registry::Voice {
        kind: "phonon".into(),
        langs: vec![lang],
        dir: dir.clone(),
        speaker: std::env::var("PHONON_SPEAKER").unwrap_or_default(),
        ..Default::default()
    };
    let t0 = std::time::Instant::now();
    let e = bia_speech::tts::Engine::load(&v).expect("load");
    let loaded = t0.elapsed();
    let t1 = std::time::Instant::now();
    let mut first = None;
    let mut pcm: Vec<f32> = vec![];
    let n = e
        .generate(&text, &mut |c, _r| {
            first.get_or_insert(t1.elapsed());
            pcm.extend_from_slice(c);
            true
        })
        .expect("generate");
    if let Ok(out) = std::env::var("PHONON_WAV") {
        let mut w = Vec::with_capacity(44 + pcm.len() * 2);
        let rate = e.sample_rate;
        let data = (pcm.len() * 2) as u32;
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&(36 + data).to_le_bytes());
        w.extend_from_slice(b"WAVEfmt ");
        for v in [16u32, 0x0001_0001, rate, rate * 2, 0x0010_0002] {
            w.extend_from_slice(&v.to_le_bytes());
        }
        w.extend_from_slice(b"data");
        w.extend_from_slice(&data.to_le_bytes());
        for s in &pcm {
            w.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
        }
        std::fs::write(out, w).expect("write wav");
    }
    let secs = n as f32 / e.sample_rate as f32;
    println!(
        "rate {} load {:.2}s first {:.0}ms audio {:.2}s in {:.2}s",
        e.sample_rate,
        loaded.as_secs_f32(),
        first.unwrap().as_secs_f64() * 1000.0,
        secs,
        t1.elapsed().as_secs_f32()
    );
}
