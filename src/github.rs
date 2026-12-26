//! Questions to the API of GitHub: the token of the user, and what to say when GitHub refuses.
use anyhow::{Context, Result, bail};
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

/// From the settings; empty without one. Kept here, as versions are read in places that know no settings.
static TOKEN: Mutex<String> = Mutex::new(String::new());
static LIMIT: Mutex<Option<Limit>> = Mutex::new(None);

/// How many requests GitHub still answers.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Limit {
    all: u64,
    left: u64,
    /// Unix time when all of them are available again.
    reset: u64,
}

fn lock<T>(m: &'static Mutex<T>) -> MutexGuard<'static, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn set_token(token: &str) {
    let mut now = lock(&TOKEN);
    if *now != token {
        *now = token.into();
        // The old numbers were for somebody else.
        *lock(&LIMIT) = None;
    }
}

/// It goes into the configuration of curl, so nothing but the letters GitHub uses.
pub fn is_token(token: &str) -> bool {
    token.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Asks `https://api.github.com/PATH`.
pub fn get(path: &str) -> Result<String> {
    let token = lock(&TOKEN).clone();
    // The token is passed through stdin: every user of the computer can see the arguments of a program.
    let mut child = Command::new("curl")
        .args(["-sSiL", "--max-time", "20", "-K", "-"])
        .arg(format!("https://api.github.com/{path}"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("cannot start curl")?;
    let mut input = child.stdin.take().context("curl has no input")?;
    if !token.is_empty() {
        input.write_all(format!("header = \"Authorization: Bearer {token}\"\n").as_bytes())?;
    }
    drop(input);
    let out = child.wait_with_output()?;
    if !out.status.success() {
        bail!("cannot ask GitHub: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    let out = String::from_utf8_lossy(&out.stdout);
    let (head, body) = split(&out);
    if let Some(limit) = limit(head) {
        *lock(&LIMIT) = Some(limit);
    }
    match refusal(head, !token.is_empty(), now()) {
        Some(why) => bail!(why),
        None => Ok(body.into()),
    }
}

/// The last headers and the body: a proxy and every redirect add headers of their own in front.
fn split(out: &str) -> (&str, &str) {
    let (mut head, mut body) = ("", out);
    while body.starts_with("HTTP/") {
        (head, body) = body.split_once("\r\n\r\n").unwrap_or((body, ""));
    }
    (head, body)
}

fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    let mut all = head.lines().filter_map(|l| l.split_once(':'));
    all.find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, value)| value.trim())
}

fn limit(head: &str) -> Option<Limit> {
    let number = |name| header(head, name)?.parse().ok();
    Some(Limit { all: number("x-ratelimit-limit")?, left: number("x-ratelimit-remaining")?, reset: number("x-ratelimit-reset")? })
}

/// Why there is no answer, and what to do about it.
fn refusal(head: &str, with_token: bool, now: u64) -> Option<String> {
    let status = head.split_whitespace().nth(1).unwrap_or("no status");
    let advice = "Add a GitHub token in the settings, on the Application tab, to get more";
    Some(match (status, limit(head)) {
        ("200", _) => return None,
        ("401", _) => "GitHub does not accept the token from the settings: it is wrong or expired. Replace or clear it \
                       on the Application tab"
            .into(),
        ("403" | "429", Some(l)) if l.left == 0 => {
            let used = format!("the GitHub limit of {} requests an hour is used up, it renews in {}", l.all, minutes(l.reset, now));
            if with_token { used } else { format!("{used}. {advice}") }
        }
        // A limit for too many requests at once, which has no number.
        ("403" | "429", _) if header(head, "retry-after").is_some() => {
            "GitHub got too many requests at once, try again in a few minutes".into()
        }
        ("404", _) => "GitHub has nothing at this address".into(),
        (status, _) => format!("GitHub answered with the error {status}"),
    })
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn minutes(reset: u64, now: u64) -> String {
    format!("{} min", reset.saturating_sub(now).div_ceil(60).max(1))
}

/// What is known about the limit after the last request, and whether nothing is left of it.
pub fn limit_note() -> Option<(String, bool)> {
    let limit = (*lock(&LIMIT))?;
    let who = if lock(&TOKEN).is_empty() { "without a token" } else { "with your token" };
    note(limit, who, now())
}

fn note(l: Limit, who: &str, now: u64) -> Option<(String, bool)> {
    // Numbers of an hour that is over say nothing.
    (l.reset > now).then(|| {
        let renews = minutes(l.reset, now);
        (format!("GitHub requests {who}: {} of {} left, renews in {renews}", l.left, l.all), l.left == 0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(status: &str, left: u64) -> String {
        format!("HTTP/2 {status} \r\nX-RateLimit-Limit: 60\r\nx-ratelimit-remaining: {left}\r\nx-ratelimit-reset: 4000")
    }

    #[test]
    fn a_used_up_limit_is_explained() {
        let why = |status, left, token| refusal(&head(status, left), token, 1000).unwrap_or_default();
        assert_eq!(why("200", 0, false), "");
        let text = why("403", 0, false);
        assert!(text.contains("60 requests an hour") && text.contains("in 50 min") && text.contains("Add a GitHub token"));
        assert!(!why("429", 0, true).contains("Add a GitHub token"));
        assert!(why("401", 5, true).contains("does not accept"));
        assert!(why("403", 5, true).contains("403"));
        assert!(refusal("HTTP/2 403\r\nretry-after: 60", false, 0).unwrap().contains("at once"));
    }

    #[test]
    fn the_last_answer_counts() {
        let out = format!("HTTP/1.1 200 Connection established\r\n\r\nHTTP/2 301\r\n\r\n{}\r\n\r\n[1]", head("200", 7));
        let (head, body) = split(&out);
        assert_eq!((limit(head).unwrap().left, body), (7, "[1]"));
    }

    #[test]
    fn the_note_is_only_about_this_hour() {
        let limit = Limit { all: 60, left: 0, reset: 4000 };
        assert_eq!(note(limit, "x", 5000), None);
        assert!(note(limit, "x", 1000).unwrap().1);
    }

    #[test]
    fn a_token_cannot_carry_other_options() {
        assert!(is_token("github_pat_11AB_c") && is_token(""));
        assert!(!is_token("a\"\nurl = \"x") && !is_token("a b"));
    }
}
