//! Against a real local Ollama (ignored by default):
//! `cargo test -p dtm-ai --test ollama_live -- --ignored --nocapture`
//! Needs `nomic-embed-text` and `llama3.2:3b` pulled. Sends only the
//! synthetic text below.

use dtm_ai::prompt::{
    answer_format, answer_messages, summary_format, summary_messages, verify_answer, verify_summary,
};
use dtm_ai::vector::{dot, normalize};
use dtm_ai::{DEFAULT_ENDPOINT, ModelBackend, OllamaClient};

#[test]
#[ignore = "needs a running local Ollama with models pulled"]
fn real_ollama_embeds_and_answers_with_citations() {
    let c = OllamaClient::new(DEFAULT_ENDPOINT).expect("client");
    let version = c.version().expect("Ollama running");
    let models = c.models().expect("models");
    eprintln!(
        "Ollama {version}; models: {:?}",
        models
            .iter()
            .map(|m| (&m.name, m.embedding))
            .collect::<Vec<_>>()
    );

    let texts = [
        "search_query: editing rust code",
        "search_document: Visual Studio Code: main.rs - digital-time-machine",
        "search_document: Spotify: Lo-fi beats playlist",
    ]
    .map(String::from);
    let t = std::time::Instant::now();
    let mut v = c.embed("nomic-embed-text", &texts).expect("embed");
    eprintln!("embedded 3 texts in {:?}, dims {}", t.elapsed(), v[0].len());
    for x in &mut v {
        normalize(x);
    }
    let (code, music) = (dot(&v[0], &v[1]), dot(&v[0], &v[2]));
    eprintln!("similarity code {code:.3} music {music:.3}");
    assert!(code > music);

    let records = vec![
        "Tue 15 Dec 2026 09:00–10:30 | 1h 30m | Visual Studio Code | main.rs - digital-time-machine".to_owned(),
        "Tue 15 Dec 2026 10:30–10:45 | 15m | Google Chrome | Rust documentation".to_owned(),
        "Tue 15 Dec 2026 11:00–11:20 | 20m | Spotify | Lo-fi beats".to_owned(),
    ];
    let facts = vec!["Measured active time: 2h 05m in 3 activities".to_owned()];
    let t = std::time::Instant::now();
    let reply = c
        .chat(
            "llama3.2:3b",
            &summary_messages("Tue 15 Dec 2026", &facts, &records),
            Some(&summary_format()),
        )
        .expect("chat");
    eprintln!("raw: {reply}");
    let v = verify_summary(&reply, &records, &facts);
    eprintln!("summary in {:?}: {v:#?}", t.elapsed());
    assert!(!v.points.is_empty());
    assert!(v.points.iter().any(|p| p.sources.contains(&0)));

    for (q, expect_found) in [
        ("What was I coding?", true),
        ("Did I listen to music?", true),
        ("Did I play video games?", false),
    ] {
        let t = std::time::Instant::now();
        let reply = c
            .chat(
                "llama3.2:3b",
                &answer_messages(q, "Tue 15 Dec 2026", &facts, &records, &[]),
                Some(&answer_format()),
            )
            .expect("chat");
        eprintln!("raw: {reply}");
        let v = verify_answer(&reply, &records, &facts);
        eprintln!("{q} ({:?}): {v:?}", t.elapsed());
        assert_eq!(!v.not_found, expect_found, "{q}");
    }
}
