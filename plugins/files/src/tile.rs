//! What the tiles on a dashboard show.

use serde_json::{Value, json};

use crate::{
    keeper::Keeper,
    paths::{shown, to_text},
};

/// Like the page writes sizes.
pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut at = 0;
    while value >= 1000. && at < 4 {
        value /= 1000.;
        at += 1;
    }
    match value < 9.95 {
        true => format!("{value:.1} {}", UNITS[at]),
        false => format!("{value:.0} {}", UNITS[at]),
    }
}

pub fn tile(keeper: &Keeper, which: &str, settings: &Value) -> Value {
    match which {
        "copies" => copies(keeper),
        _ => newest(keeper, settings["folder"].as_str().unwrap_or("")),
    }
}

fn newest(keeper: &Keeper, folder: &str) -> Value {
    let folder = match folder.trim() {
        "" => "~/Downloads",
        folder => folder,
    };
    match keeper.newest(folder, 4) {
        Ok((path, files)) => {
            let name = shown(crate::paths::name_of(&path));
            let line = |(name, data): &(std::ffi::OsString, crate::folder::Data)| {
                json!({ "title": shown(name), "text": size(data.size),
                    "open": to_text(path.join(name).as_os_str()) })
            };
            let tasks: Vec<_> = files.iter().map(line).collect();
            let mut answer = json!({ "title": format!("Newest in {name}"), "tasks": tasks,
                "open": to_text(path.as_os_str()) });
            if tasks.is_empty() {
                answer["text"] = "No files in here yet.".into();
            }
            answer
        }
        Err(refusal) => {
            json!({ "title": "Newest files", "status": "failed", "text": refusal.error })
        }
    }
}

fn copies(keeper: &Keeper) -> Value {
    let jobs = keeper.jobs.show();
    let Some(job) = jobs.get(0) else {
        return json!({ "title": "Copies", "text": "Nothing is being copied." });
    };
    let verb = if job["move"] == true {
        "Moving"
    } else {
        "Copying"
    };
    let (done, size) = (job["done"].as_u64(), job["size"].as_u64());
    let part = 100 * done.unwrap_or(0) / size.unwrap_or(0).max(1);
    let status = match job["stage"].as_str() {
        Some("paused") => "blocked",
        Some("queued") => "queued",
        _ => "running",
    };
    let more = jobs.as_array().map_or(0, |jobs| jobs.len() - 1);
    let text = match (job["waits"].as_str(), more) {
        (Some(waits), _) => waits.into(),
        (None, 0) => String::new(),
        (None, more) => format!("{more} more after it"),
    };
    json!({ "title": format!("{verb} {}", job["what"].as_str().unwrap_or_default()),
        "status": status, "progress": part.min(100), "text": text })
}

#[cfg(test)]
mod tests {
    use super::size;

    #[test]
    fn sizes_are_short() {
        for (bytes, words) in [
            (0, "0 B"),
            (999, "999 B"),
            (1000, "1.0 KB"),
            (9_949, "9.9 KB"),
            (9_990, "10 KB"),
            (52_300_000, "52 MB"),
            (4_700_000_000, "4.7 GB"),
            (7_000_000_000_000_000, "7000 TB"),
        ] {
            assert_eq!(size(bytes), words);
        }
    }
}
