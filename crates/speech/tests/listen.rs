//! The real model on a short recording. A speech synthesiser reads it out:
//! "Welcome to my kitchen. Today we are making soup with potatoes and
//! carrots."

use editor_speech::{Ask, Speech, LANGUAGES, STEP};

fn recording() -> Vec<f32> {
    include_bytes!("kitchen.wav")[44..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect()
}

#[test]
fn a_recording_is_written_down() {
    let speech = Speech::new(include_bytes!("../model/whisper-base.bin")).unwrap();
    let sound = recording();
    // Nothing but the voice makes a sound here.
    let voice: Vec<f32> = sound.chunks_exact(STEP).map(|s| if s.iter().any(|v| v.abs() > 0.02) { 1.0 } else { 0.0 }).collect();
    let mut told = Vec::new();
    let (language, words) = speech
        .write_down(&sound, &voice, Ask { language: None, into_english: false }, &mut |p| {
            told.push(p);
            true
        })
        .unwrap();
    assert_eq!(LANGUAGES[language].0, "en");
    let text: String = words.iter().map(|w| w.text.as_str()).collect();
    assert_eq!(text.trim(), "Welcome to my kitchen. Today we are making soup with potatoes and carrots.");
    // One word after the other, and the pause is between the sentences.
    assert!(words.iter().all(|w| w.start < w.end) && words.windows(2).all(|p| p[0].end <= p[1].start + 0.01), "{words:?}");
    let (kitchen, today) = (&words[3], &words[4]);
    assert!((1.2..1.7).contains(&kitchen.end) && (1.7..2.2).contains(&today.start), "{words:?}");
    assert!(told.windows(2).all(|p| p[0] <= p[1]) && told.last().is_some_and(|p| *p <= 1.0), "{told:?}");

    // It can be stopped, and silence has no words in it.
    assert!(speech.write_down(&sound, &voice, Ask { language: Some(0), into_english: false }, &mut |_| false).is_none());
    let (_, none) = speech.write_down(&vec![0.0; 80_000], &vec![0.0; 500], Ask { language: None, into_english: false }, &mut |_| true).unwrap();
    assert!(none.is_empty(), "{none:?}");
}
