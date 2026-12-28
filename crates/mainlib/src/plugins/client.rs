//! The web service's way to reach the program of a plugin. Each person has their own, which
//! runs as them and listens on a socket that only the web service can open.

use std::{path::Path, time::Duration};

use plugin_kit::{
    Caller, Message,
    link::{News, Server, Wish},
};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{
        UnixStream,
        unix::{OwnedReadHalf, OwnedWriteHalf},
    },
};

use crate::defaults;

async fn open(socket: &Path, caller: Caller, request: Value) -> std::io::Result<UnixStream> {
    let link = None;
    begin(
        socket,
        &Message {
            caller,
            request,
            link,
        },
    )
    .await
}

async fn begin(socket: &Path, message: &Message) -> std::io::Result<UnixStream> {
    let mut stream = UnixStream::connect(socket).await?;
    let mut line = serde_json::to_vec(message)?;
    line.push(b'\n');
    stream.write_all(&line).await?;
    Ok(stream)
}

/// Why a program gave no answer.
#[derive(Debug, PartialEq)]
pub enum Failed {
    /// It may still do what it was asked.
    TooLong,
    Broken(String),
}

impl std::fmt::Display for Failed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooLong => write!(f, "its program took too long"),
            Self::Broken(why) => write!(f, "{why}"),
        }
    }
}

/// Asks once. The answer is a JSON object with `ok`.
pub async fn ask(
    socket: &Path,
    caller: Caller,
    request: Value,
    longest: Duration,
) -> Result<Value, Failed> {
    let broken = |why: String| Err(Failed::Broken(why));
    let talk = async {
        let stream = open(socket, caller, request).await?;
        let mut answer = Vec::new();
        let mut limited = stream.take(defaults::PLUGIN_ANSWER_SIZE);
        limited.read_to_end(&mut answer).await?;
        Ok::<_, std::io::Error>(serde_json::from_slice::<Value>(&answer)?)
    };
    match tokio::time::timeout(longest, talk).await {
        Ok(Ok(answer)) if answer["ok"].is_boolean() => Ok(answer),
        Ok(Ok(_)) => broken("its program answered something odd".into()),
        Ok(Err(error)) => broken(format!("its program did not answer: {error}")),
        Err(_) => Err(Failed::TooLong),
    }
}

/// The events of a program, as the lines it sends.
pub struct EventLines(BufReader<UnixStream>);

/// Opens the events after `since`.
pub async fn events(socket: &Path, caller: Caller, since: u64) -> Result<EventLines, String> {
    let request = json!({ "events": { "since": since } });
    let stream = open(socket, caller, request).await;
    let stream = stream.map_err(|error| format!("its program did not answer: {error}"))?;
    Ok(EventLines(BufReader::new(stream)))
}

impl EventLines {
    /// The next event. Empty lines only show that the program is still there.
    pub async fn next(&mut self) -> Option<String> {
        loop {
            let mut line = String::new();
            let mut limited = (&mut self.0).take(defaults::PLUGIN_ANSWER_SIZE);
            limited.read_line(&mut line).await.ok()?;
            if !line.ends_with('\n') {
                return None;
            }
            if line.len() > 1 {
                return Some(line);
            }
        }
    }
}

/// What a program wants of linked servers.
pub struct Heard(BufReader<OwnedReadHalf>);

/// The way back to it.
pub struct Tells(OwnedWriteHalf);

/// Opens the connection over which a program asks linked servers.
pub async fn link(
    socket: &Path,
    user: &str,
    servers: Vec<Server>,
) -> std::io::Result<(Heard, Tells)> {
    let message = Message {
        caller: Caller::person(user),
        request: Value::Null,
        link: Some(servers),
    };
    let (read, write) = begin(socket, &message).await?.into_split();
    Ok((Heard(BufReader::new(read)), Tells(write)))
}

impl Heard {
    /// The next wish. Nothing if the program is gone or makes no sense.
    pub async fn next(&mut self) -> Option<Wish> {
        let mut line = String::new();
        let mut limited = (&mut self.0).take(plugin_kit::LONGEST_REQUEST);
        limited.read_line(&mut line).await.ok()?;
        serde_json::from_str(&line).ok()
    }
}

impl Tells {
    /// Without news it only shows that the dashboard is still there.
    pub async fn send(&mut self, news: Option<&News>) -> std::io::Result<()> {
        let mut line = news
            .map(serde_json::to_vec)
            .transpose()?
            .unwrap_or_default();
        line.push(b'\n');
        self.0.write_all(&line).await
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use tokio::net::UnixListener;

    use super::*;

    /// A program that reads one line and answers with this text.
    fn says(name: &str, text: &'static str) -> PathBuf {
        let file = crate::testing::temp_dir().join(name);
        let listener = UnixListener::bind(&file).unwrap();
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut stream = BufReader::new(stream);
            stream.read_line(&mut String::new()).await.unwrap();
            stream.write_all(text.as_bytes()).await.unwrap();
        });
        file
    }

    #[tokio::test]
    async fn only_an_answer_with_ok_counts() {
        let second = Duration::from_secs(1);
        for (name, text, wanted) in [
            ("good", r#"{"ok":false,"a":1}"#, None),
            ("list", "[1]", Some("odd")),
            ("words", r#"{"ok":"yes"}"#, Some("odd")),
            ("half", r#"{"ok":tr"#, Some("did not answer")),
        ] {
            let file = says(name, text);
            let answer = ask(&file, Caller::person("alex"), json!({}), second).await;
            match wanted {
                None => assert_eq!(answer.unwrap()["a"], 1),
                Some(words) => assert!(answer.unwrap_err().to_string().contains(words), "{name}"),
            }
        }
    }

    #[tokio::test]
    async fn a_program_gets_only_so_much_time() {
        let file = crate::testing::temp_dir().join("silent");
        let _silent = UnixListener::bind(&file).unwrap();
        let short = Duration::from_millis(20);
        let answer = ask(&file, Caller::person("alex"), json!({}), short).await;
        assert_eq!(answer, Err(Failed::TooLong));
    }

    #[tokio::test]
    async fn events_come_line_by_line_without_the_empty_ones() {
        let file = says("events", "\n{\"id\":1}\n\n\n{\"id\":2}\n{\"id\":");
        let mut events = events(&file, Caller::person("alex"), 0).await.unwrap();
        assert_eq!(events.next().await.as_deref(), Some("{\"id\":1}\n"));
        assert_eq!(events.next().await.as_deref(), Some("{\"id\":2}\n"));
        assert_eq!(events.next().await, None, "half a line is not an event");
    }
}
