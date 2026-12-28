//! How much a model can remember, and everything that follows from it: which setup an agent
//! gets, how long an answer may be, and when the older part of a chat is shortened. Any size
//! works from LEAST_MEMORY up, without another change.

use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpStream},
    time::Instant,
};

use serde::Serialize;
use serde_json::Value;

use crate::{
    local::{self, Local},
    settings::{
        ASK_FOR, CLAUDE_MEMORY, FULL_FROM, LEAST_MEMORY, LONGEST_ANSWER, SHORTEN_AT, START_FULL,
        START_LIGHT,
    },
};

/// Claude's program (2.1.358) shortens a chat this far before the end of the memory it was told
/// about, counted from the part it keeps for its answer. It keeps at most 20,000 for that.
const PROGRAM_STOPS: u64 = 13_000;
const PROGRAM_KEEPS: u64 = 20_000;

/// How an agent uses a memory of this size.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Fit {
    pub size: u64,
    /// Too small for any agent.
    pub small: bool,
    /// Few tools and short instructions.
    pub light: bool,
    pub start: u64,
    pub answer: u64,
    /// Older messages are shortened here.
    pub shorten: u64,
}

pub fn fit_to(size: u64) -> Fit {
    let light = size < FULL_FROM;
    let answer = (size / 8).clamp(1_000, LONGEST_ANSWER);
    Fit {
        size,
        small: size < LEAST_MEMORY,
        light,
        start: if light { START_LIGHT } else { START_FULL },
        answer,
        shorten: (size.saturating_sub(answer) * 85 / 100).min(SHORTEN_AT),
    }
}

impl Fit {
    /// The size to tell Claude's program, so that it shortens the chat at `shorten` and not
    /// where it would by itself: far too early in a small memory.
    pub fn told(&self) -> u64 {
        self.shorten + self.answer.min(PROGRAM_KEEPS) + PROGRAM_STOPS
    }

    /// The most that one tool may add at once.
    pub fn one_tool(&self) -> u64 {
        (self.size / 8).min(25_000)
    }

    /// Letters of an old chat that fit when an agent starts again without its memory: half of
    /// what is free, at about three letters for a token.
    pub fn retold(&self) -> usize {
        let free = self.shorten.saturating_sub(self.start) / 2 * 3;
        free.min(60_000) as usize
    }
}

/// The size of a local model's memory, if it is known.
pub fn known(model: &str, locals: &[Local]) -> Option<u64> {
    match model.strip_prefix(local::PREFIX) {
        None => Some(CLAUDE_MEMORY),
        Some(name) => locals.iter().find(|m| m.name == name)?.memory,
    }
}

pub fn of(model: &str, locals: &[Local]) -> Fit {
    fit_to(known(model, locals).unwrap_or(LEAST_MEMORY))
}

/// What a person types: 32768, 32,768, 32k or 1M.
pub fn parse(text: &str) -> Option<u64> {
    let text = text.trim().to_lowercase();
    let (digits, times) = match text.strip_suffix(['k', 'm']) {
        Some(rest) if text.ends_with('k') => (rest, 1e3),
        Some(rest) => (rest, 1e6),
        None => (text.as_str(), 1.0),
    };
    let digits = digits.trim();
    let mut groups = digits.split([',', ' ']);
    let first = groups.next()?;
    let grouped = digits.contains([',', ' ']);
    let fits = |g: &str| g.len() == 3 && g.bytes().all(|b| b.is_ascii_digit());
    if first.is_empty() || (grouped && first.len() > 3) || !groups.all(fits) {
        return None;
    }
    if !first
        .bytes()
        .all(|b| b.is_ascii_digit() || (!grouped && b == b'.'))
    {
        return None;
    }
    let size = digits.replace([',', ' '], "").parse::<f64>().ok()? * times;
    (1.0..=1e8).contains(&size).then_some(size.round() as u64)
}

/// 32768 gives 32k, and 8000 gives 8k.
pub fn in_words(size: u64) -> String {
    let thousand: u32 = if size.is_multiple_of(1024) {
        1024
    } else {
        1000
    };
    match size {
        ..10_000 => {
            let text = format!("{:.1}", size as f64 / f64::from(thousand));
            format!("{}k", text.trim_end_matches(".0"))
        }
        _ => format!(
            "{}k",
            (size + u64::from(thousand) / 2) / u64::from(thousand)
        ),
    }
}

pub fn too_small(size: u64, via: &str) -> String {
    let how = match via {
        "Ollama" => ". In Ollama, raise \"Context length\" in its settings",
        _ => "",
    };
    let (size, least) = (in_words(size), in_words(LEAST_MEMORY));
    format!("{size} of memory is too small. An agent needs at least {least}{how}")
}

/// Asks the server of a local model how much memory the model has now. Each program that runs
/// models has its own place for that.
pub fn ask(model: &Local) -> Result<u64, String> {
    let address = local::address(model)?;
    let host = address
        .strip_prefix("http://")
        .ok_or("Only a server without encryption can be asked. Type the size yourself")?;
    let until = Instant::now() + ASK_FOR;
    for (path, find) in PLACES {
        if let Some(size) = get(host, path, until).and_then(|answer| find(&answer, &model.name)) {
            return Ok(size);
        }
    }
    Err(match model.via.as_str() {
        "Ollama" => {
            "Ollama tells the size only while the model is loaded. Send it a message first, or type the size"
        }
        _ => "This server does not tell the size. Type it yourself",
    }
    .into())
}

type Find = fn(&Value, &str) -> Option<u64>;
const PLACES: [(&str, Find); 4] = [
    // Ollama, for the models that are loaded
    ("/api/ps", |answer, name| {
        let latest = format!("{name}:latest");
        let is = |m: &&Value| m["name"] == name || m["name"] == *latest;
        answer["models"].as_array()?.iter().find(is)?["context_length"].as_u64()
    }),
    // llama.cpp, which runs one model
    ("/props", |answer, _| {
        answer["default_generation_settings"]["n_ctx"].as_u64()
    }),
    // LM Studio. Its max_context_length is not what the model was loaded with
    ("/api/v0/models", |answer, name| {
        one(answer, name)?["loaded_context_length"].as_u64()
    }),
    ("/v1/models", |answer, name| {
        one(answer, name)?["max_model_len"].as_u64()
    }),
];

fn one<'a>(answer: &'a Value, name: &str) -> Option<&'a Value> {
    answer["data"].as_array()?.iter().find(|m| m["id"] == name)
}

/// One small request. A server that is slow or sends something else gives nothing.
fn get(host: &str, path: &str, until: Instant) -> Option<Value> {
    let at: SocketAddr = host.parse().ok()?;
    let left = until.checked_duration_since(Instant::now())?;
    let mut stream = TcpStream::connect_timeout(&at, left).ok()?;
    stream.set_write_timeout(Some(ASK_FOR)).ok()?;
    write!(
        stream,
        "GET {path} HTTP/1.0\r\nHost: {host}\r\nAccept: application/json\r\nConnection: close\r\n\r\n"
    )
    .ok()?;
    let mut answer = Vec::new();
    let mut part = [0; 8192];
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() || answer.len() > 4 * 1024 * 1024 {
            return None;
        }
        stream.set_read_timeout(Some(left)).ok()?;
        match stream.read(&mut part).ok()? {
            0 => break,
            n => answer.extend_from_slice(&part[..n]),
        }
    }
    let text = String::from_utf8_lossy(&answer);
    let (head, body) = text.split_once("\r\n\r\n")?;
    let good = head.split(' ').nth(1) == Some("200");
    good.then(|| serde_json::from_str(body).ok())?
}

#[cfg(test)]
pub mod tests {
    use std::{
        io::{BufRead, BufReader},
        net::TcpListener,
        thread,
    };

    use super::*;

    fn model(via: &str, url: String) -> Local {
        Local {
            name: "qwen".into(),
            via: via.into(),
            url,
            think: false,
            memory: None,
        }
    }

    /// A server that answers one place with this text, and every other with an error.
    pub fn server(place: &'static str, body: &'static str) -> String {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", server.local_addr().unwrap());
        thread::spawn(move || {
            for mut stream in server.incoming().flatten() {
                let mut asked = String::new();
                let mut lines = BufReader::new(stream.try_clone().unwrap());
                let _ = lines.read_line(&mut asked);
                let mut rest = String::new();
                while lines.read_line(&mut rest).is_ok_and(|n| n > 2) {}
                let good = asked.starts_with(&format!("GET {place} "));
                let (status, body) = if good {
                    ("200 OK", body)
                } else {
                    ("404 No", "{}")
                };
                let _ = write!(stream, "HTTP/1.0 {status}\r\nX: y\r\n\r\n{body}");
            }
        });
        url
    }

    #[test]
    fn everything_follows_from_the_size() {
        let is = |size, light, answer, shorten| {
            let fit = fit_to(size);
            assert_eq!(
                (fit.light, fit.answer, fit.shorten),
                (light, answer, shorten)
            );
        };
        is(8_000, true, 1_000, 5_950);
        is(16_384, true, 2_048, 12_185);
        is(31_999, true, 3_999, 23_800);
        is(32_000, false, 4_000, 23_800);
        is(131_072, false, 16_384, 97_484);
        is(1_000_000, false, 32_000, 367_000);
        assert!(fit_to(7_999).small && !fit_to(8_000).small);
        assert_eq!((fit_to(8_000).start, fit_to(32_000).start), (3_700, 12_500));
    }

    #[test]
    fn an_agent_always_has_room_to_work_in() {
        for size in (8_000..400_000).step_by(1_000) {
            let fit = fit_to(size);
            assert!(fit.start < fit.shorten, "{fit:?}");
            assert!(fit.shorten + fit.answer < fit.size, "{fit:?}");
            assert!(fit.one_tool() + fit.start < fit.shorten, "{fit:?}");
        }
    }

    #[test]
    fn the_program_is_told_a_size_that_makes_it_shorten_in_time() {
        // Measured with the program itself, see docs/STATUS.md
        assert_eq!(fit_to(8_000).told(), 19_950);
        assert_eq!(fit_to(131_072).told(), 97_484 + 16_384 + 13_000);
        assert_eq!(fit_to(1_000_000).told(), 400_000);
        assert_eq!(
            (fit_to(8_000).one_tool(), fit_to(1_000_000).one_tool()),
            (1_000, 25_000)
        );
        assert_eq!(
            (fit_to(8_000).retold(), fit_to(1_000_000).retold()),
            (3_375, 60_000)
        );
        assert_eq!(fit_to(1_000).retold(), 0);
    }

    #[test]
    fn a_size_is_read_as_people_write_it() {
        for (text, size) in [
            ("32768", 32_768),
            ("32,768", 32_768),
            ("131,072", 131_072),
            ("1 000 000", 1_000_000),
            (" 32k ", 32_000),
            ("32 K", 32_000),
            ("1M", 1_000_000),
            ("1.5m", 1_500_000),
            ("100m", 100_000_000),
        ] {
            assert_eq!(parse(text), Some(size), "{text}");
        }
        for wrong in [
            "", "k", "big", "-5", "0", "32,76", "3276,800", ",123", "1.2.3", "1.5,000", "101m",
            "1e5", "32kb", "inf",
        ] {
            assert_eq!(parse(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_size_is_short_in_words() {
        for (size, words) in [
            (4_096, "4k"),
            (8_000, "8k"),
            (6_100, "6.1k"),
            (32_768, "32k"),
            (12_600, "13k"),
        ] {
            assert_eq!(in_words(size), words);
        }
        assert_eq!(
            too_small(4_096, "Ollama"),
            "4k of memory is too small. An agent needs at least 8k. In Ollama, raise \"Context length\" in its settings"
        );
        assert!(too_small(4_096, "llama.cpp").ends_with("at least 8k"));
    }

    #[test]
    fn claudes_models_and_local_ones_have_their_own_size() {
        let mut local = model("Ollama", String::new());
        assert_eq!(known("claude-opus-5-6", &[]), Some(1_000_000));
        assert_eq!(known("local:qwen", std::slice::from_ref(&local)), None);
        assert_eq!(of("local:qwen", std::slice::from_ref(&local)).size, 8_000);
        local.memory = Some(65_536);
        assert_eq!(of("local:qwen", &[local]).size, 65_536);
        assert_eq!(known("local:gone", &[]), None);
    }

    #[test]
    fn each_kind_of_server_is_asked_in_its_own_way() {
        let ps = r#"{"models":[{"name":"other","context_length":1},{"name":"qwen:latest","context_length":4096}]}"#;
        for (place, body, size) in [
            ("/api/ps", ps, 4_096),
            (
                "/props",
                r#"{"default_generation_settings":{"n_ctx":8192}}"#,
                8_192,
            ),
            (
                "/api/v0/models",
                r#"{"data":[{"id":"qwen","max_context_length":9,"loaded_context_length":16384}]}"#,
                16_384,
            ),
            (
                "/v1/models",
                r#"{"data":[{"id":"qwen","max_model_len":32768}]}"#,
                32_768,
            ),
        ] {
            assert_eq!(
                ask(&model("Other", server(place, body))),
                Ok(size),
                "{place}"
            );
        }
    }

    #[test]
    fn an_answer_without_end_is_not_read() {
        let answer = |megabytes: usize| {
            let filler = "x".repeat(megabytes * 1024 * 1024);
            let body = format!(
                r#"{{"filler":"{filler}","default_generation_settings":{{"n_ctx":4096}}}}"#
            );
            ask(&model("Other", server("/props", body.leak())))
        };
        assert_eq!(answer(2), Ok(4096));
        assert!(answer(5).is_err());
    }

    #[test]
    fn a_server_that_does_not_know_says_what_to_do() {
        let idle = ask(&model("Ollama", server("/api/ps", r#"{"models":[]}"#)));
        assert!(idle.unwrap_err().contains("while the model is loaded"));
        let odd = ask(&model("Other", server("/props", "not json")));
        assert!(odd.unwrap_err().contains("Type it yourself"));
        let far = ask(&model("Other", "http://8.8.8.8".into()));
        assert!(far.unwrap_err().contains("own network"));
        let safe = ask(&model("Other", "https://127.0.0.1:1".into()));
        assert!(safe.unwrap_err().contains("without encryption"));
    }
}
