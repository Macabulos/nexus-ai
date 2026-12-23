//! Repairs commands that speech recognition almost got right ("open wave").

const APPS: [&str; 17] = [
    "brave", "chrome", "edge", "firefox", "notepad", "calculator", "paint", "file explorer", "settings", "vs code",
    "word", "excel", "powerpoint", "outlook", "wordpad", "snipping tool", "task manager",
];
const PHRASES: [&str; 5] =
    ["take a screenshot", "list open windows", "read the screen", "what time is it", "system info"];

/// The known command that sounds like `text`, or `text` itself when none is close enough.
pub fn correct(text: String) -> String {
    let heard = letters(&text);
    let apps = ["open", "close"].iter().flat_map(|verb| APPS.iter().map(move |app| format!("{verb} {app}")));
    let mut scored: Vec<(f64, String)> = apps
        .chain(PHRASES.iter().map(|p| p.to_string()))
        .map(|command| {
            let known = letters(&command);
            (distance(&heard, &known) as f64 / known.len().max(heard.len()) as f64, command)
        })
        .collect();
    scored.sort_by(|a, b| a.0.total_cmp(&b.0));
    // shortcut: compares letters, not sounds; the limit comes from recordings of one speaker.
    if scored[0].0 <= 0.28 && scored[0].0 < scored[1].0 {
        scored.swap_remove(0).1
    } else {
        text
    }
}

fn letters(text: &str) -> Vec<char> {
    text.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

/// Levenshtein distance.
fn distance(a: &[char], b: &[char]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut previous = i;
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let replaced = previous + usize::from(x != y);
            previous = row[j + 1];
            row[j + 1] = replaced.min(previous + 1).min(row[j] + 1);
        }
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use super::correct;

    #[test]
    fn repairs_near_misses_and_leaves_the_rest() {
        for (heard, command) in [
            ("Open wave", "open brave"),
            ("Open brain", "open brave"),
            ("Take a spin shot", "take a screenshot"),
            ("This open windows", "list open windows"),
            ("Open Notepad", "open notepad"),
        ] {
            assert_eq!(correct(heard.to_string()), command);
        }
        for other in ["Open YouTube", "Open facebook.com", "Close the window", "What is the capital of France?", "Stop", "Yes", ""] {
            assert_eq!(correct(other.to_string()), other);
        }
    }
}
