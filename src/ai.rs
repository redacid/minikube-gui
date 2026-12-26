//! Models behind the assistant: Claude Code or Codex on this computer, the API of Anthropic, or one compatible with OpenAI.
use crate::assistant::{Step, run};
use crate::config::Config;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

pub const PROVIDERS: [&str; 4] = ["claude", "codex", "anthropic", "openai"];
const ANTHROPIC_MODEL: &str = "claude-opus-5-6";
const TIME: Duration = Duration::from_secs(15 * 60);

/// Who gets the conversation, to be shown to the user.
pub fn name(cfg: &Config) -> String {
    let who = match cfg.ai_provider.as_str() {
        "claude" => "Claude Code",
        "codex" => "Codex",
        "anthropic" => "Anthropic API",
        _ => "OpenAI compatible API",
    };
    let model = match (cfg.ai_provider.as_str(), cfg.ai_model.as_str()) {
        ("anthropic", "") => ANTHROPIC_MODEL,
        (_, model) => model,
    };
    if model.is_empty() { who.into() } else { format!("{who}, {model}") }
}

fn schema() -> Value {
    let text = json!({"type": "string"});
    json!({
        "type": "object",
        "properties": {
            "message": text,
            "commands": {"type": "array", "items": {
                "type": "object",
                "properties": {
                    "program": {"type": "string", "enum": ["kubectl", "helm", "mkctl", "settings"]},
                    "args": {"type": "array", "items": text},
                    "input": text,
                    "why": text,
                },
                "required": ["program", "args", "input", "why"],
                "additionalProperties": false,
            }},
        },
        "required": ["message", "commands"],
        "additionalProperties": false,
    })
}

/// Asks for the next step. `history` is by turns the user and the model, the user first and last.
pub fn ask(cfg: &Config, system: &str, history: &[String], cancel: &AtomicBool) -> Result<Step> {
    let dir = TempDir::new()?;
    let text = match cfg.ai_provider.as_str() {
        "claude" => claude(cfg, system, history, &dir.0, cancel)?,
        "codex" => codex(cfg, system, history, &dir.0, cancel)?,
        "anthropic" => anthropic(cfg, system, history, &dir.0, cancel)?,
        _ => openai(cfg, system, history, &dir.0, cancel)?,
    };
    parse(&text)
}

/// Takes the JSON object out of the answer: some models put words or a code block around it.
pub fn parse(text: &str) -> Result<Step> {
    let (Some(from), Some(to)) = (text.find('{'), text.rfind('}')) else {
        ensure!(!text.trim().is_empty(), "the model gave an empty answer");
        bail!("the model did not answer in the agreed form: {}", text.trim().chars().take(300).collect::<String>());
    };
    serde_json::from_str(text.get(from..=to).unwrap_or_default()).context("the model did not answer in the agreed form, try again")
}

/// A private folder for what must not be in the arguments of a program, where every user could see it.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Result<Self> {
        Ok(Self(crate::run::capture("mktemp", &["-d"])?.into()))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The agents take one text, not a list of turns.
fn transcript(history: &[String]) -> String {
    let turns = history.iter().enumerate().map(|(i, text)| format!("<{0}>\n{text}\n</{0}>", if i % 2 == 0 { "user" } else { "assistant" }));
    format!("The conversation so far. Give the next answer of the assistant.\n\n{}", turns.collect::<Vec<_>>().join("\n"))
}

/// A program started from a menu often has no `~/.local/bin` in `PATH`, where the agents install themselves.
fn agent(program: &str) -> Command {
    let dirs = std::env::var_os("PATH").unwrap_or_default();
    let mut dirs: Vec<_> = std::env::split_paths(&dirs).collect();
    dirs.push(crate::tools::expand("~/.local/bin"));
    let file = dirs.iter().map(|d| d.join(program)).find(|f| f.is_file());
    let mut cmd = Command::new(file.unwrap_or_else(|| program.into()));
    if let Ok(path) = std::env::join_paths(dirs) {
        cmd.env("PATH", path);
    }
    cmd
}

/// Output of the program, also when it fails: then it says why.
fn output(cmd: Command, input: &str, cancel: &AtomicBool) -> (String, Result<()>) {
    let lines = Mutex::new(String::new());
    let result = run(cmd, Some(input), true, TIME, cancel, &|line| {
        let mut all = lines.lock().unwrap_or_else(|e| e.into_inner());
        all.push_str(&line);
        all.push('\n');
    });
    (lines.into_inner().unwrap_or_else(|e| e.into_inner()), result)
}

/// Adds what the program printed, if it got as far as printing.
fn explain(result: Result<()>, out: &str) -> Result<()> {
    let why = last_lines(out);
    if why.is_empty() { result } else { result.context(why) }
}

fn last_lines(text: &str) -> String {
    let lines: Vec<_> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(4)..].join("\n").chars().take(600).collect()
}

/// Without tools, settings and MCP servers of the user: the only way to act is the answer.
fn claude(cfg: &Config, system: &str, history: &[String], dir: &Path, cancel: &AtomicBool) -> Result<String> {
    let mut cmd = agent("claude");
    cmd.current_dir(dir).args(["-p", "--output-format", "json", "--tools", "", "--strict-mcp-config", "--setting-sources", ""]);
    cmd.args(["--no-session-persistence", "--system-prompt", system, "--json-schema", &schema().to_string()]);
    if !cfg.ai_model.is_empty() {
        cmd.args(["--model", &cfg.ai_model]);
    }
    let (out, result) = output(cmd, &transcript(history), cancel);
    let answer = out.lines().find_map(|l| serde_json::from_str::<Value>(l).ok().filter(|v| v["type"] == "result"));
    let Some(answer) = answer else {
        explain(result, &out)?;
        bail!("Claude Code gave no answer: {}", last_lines(&out));
    };
    if answer["is_error"] == true {
        bail!("Claude Code: {}", answer["result"].as_str().unwrap_or("unknown error"));
    }
    Ok(match &answer["structured_output"] {
        Value::Null => answer["result"].as_str().unwrap_or_default().into(),
        step => step.to_string(),
    })
}

fn codex(cfg: &Config, system: &str, history: &[String], dir: &Path, cancel: &AtomicBool) -> Result<String> {
    let (form, answer) = (dir.join("schema.json"), dir.join("answer"));
    std::fs::write(&form, schema().to_string())?;
    let work = dir.join("work");
    std::fs::create_dir(&work)?;
    let mut cmd = agent("codex");
    cmd.current_dir(work).args(["exec", "--skip-git-repo-check", "--ephemeral", "--ignore-user-config", "--ignore-rules", "--sandbox", "read-only"]);
    cmd.args(["--disable", "shell_tool", "--disable", "apps", "--disable", "plugins", "--color", "never", "--output-schema"]).arg(form).arg("--output-last-message").arg(&answer);
    if !cfg.ai_model.is_empty() {
        cmd.args(["--model", &cfg.ai_model]);
    }
    cmd.arg("-");
    let (out, result) = output(cmd, &format!("{system}\n\n{}", transcript(history)), cancel);
    explain(result, &out)?;
    std::fs::read_to_string(answer).context("Codex gave no answer")
}

/// Sends JSON with curl. The key goes through stdin and the body through a private file.
fn post(url: &str, headers: &[String], body: &Value, dir: &Path, cancel: &AtomicBool) -> Result<Value> {
    let file = dir.join("body.json");
    std::fs::write(&file, body.to_string())?;
    let mut cmd = Command::new("curl");
    cmd.args(["-sS", "--max-time", "900", "-K", "-", "-H", "content-type: application/json", "--data-binary"]);
    cmd.arg(format!("@{}", file.display())).args(["-w", "\n%{http_code}", url]);
    let headers: String = headers.iter().map(|h| format!("header = \"{h}\"\n")).collect();
    let (out, result) = output(cmd, &headers, cancel);
    explain(result, &out)?;
    let (text, status) = out.trim_end().rsplit_once('\n').context("the API gave no answer")?;
    let answer: Value = serde_json::from_str(text).unwrap_or_default();
    if status != "200" {
        let why = answer["error"]["message"].as_str().or(answer["error"].as_str()).map_or_else(|| last_lines(text), String::from);
        let advice = if status == "401" { ". Check the key in the settings, on the Assistant tab" } else { "" };
        bail!("the API answered with the error {status}: {why}{advice}");
    }
    ensure!(answer.is_object(), "the API did not answer with JSON: {}", last_lines(text));
    Ok(answer)
}

fn base<'a>(cfg: &'a Config, default: &'a str) -> &'a str {
    if cfg.ai_url.is_empty() { default } else { cfg.ai_url.trim_end_matches('/') }
}

fn turns(history: &[String]) -> Vec<Value> {
    let role = |i| if i % 2 == 0 { "user" } else { "assistant" };
    history.iter().enumerate().map(|(i, text)| json!({"role": role(i), "content": text})).collect()
}

fn anthropic(cfg: &Config, system: &str, history: &[String], dir: &Path, cancel: &AtomicBool) -> Result<String> {
    ensure!(!cfg.ai_key.is_empty(), "the Anthropic API needs a key: add it in the settings, on the Assistant tab");
    let model = if cfg.ai_model.is_empty() { ANTHROPIC_MODEL } else { &cfg.ai_model };
    let mut headers = vec![format!("x-api-key: {}", cfg.ai_key), "anthropic-version: 2023-06-01".into()];
    let mut body = json!({
        "model": model,
        "max_tokens": 16000,
        "system": system,
        "messages": turns(history),
        "cache_control": {"type": "ephemeral"},
        "output_config": {"format": {"type": "json_schema", "schema": schema()}},
    });
    // Another model answers when this one refuses by mistake. Only for the model known to have it.
    if model == ANTHROPIC_MODEL {
        headers.push("anthropic-beta: server-side-fallback-2026-07-01".into());
        body["fallbacks"] = "default".into();
    }
    let answer = post(&format!("{}/v1/messages", base(cfg, "https://api.anthropic.com")), &headers, &body, dir, cancel)?;
    anthropic_text(&answer)
}

fn anthropic_text(answer: &Value) -> Result<String> {
    match answer["stop_reason"].as_str() {
        Some("refusal") => bail!("the model refused to answer this"),
        Some("max_tokens") => bail!("the answer was too long, ask for a smaller step"),
        Some("model_context_window_exceeded") => bail!("the conversation is too long, start a new one"),
        Some("schema_enforcement_failed") => bail!("the model did not answer in the agreed form, try again"),
        _ => {}
    }
    let blocks = answer["content"].as_array().context("the API gave no answer")?;
    Ok(blocks.iter().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect())
}

/// Only what every compatible server knows; the form of the answer is in the instructions.
fn openai(cfg: &Config, system: &str, history: &[String], dir: &Path, cancel: &AtomicBool) -> Result<String> {
    ensure!(!cfg.ai_model.is_empty(), "choose the model in the settings, on the Assistant tab");
    let mut messages = vec![json!({"role": "system", "content": system})];
    messages.extend(turns(history));
    // Servers on this computer need no key.
    let headers: Vec<_> = Some(&cfg.ai_key).filter(|k| !k.is_empty()).map(|k| format!("authorization: Bearer {k}")).into_iter().collect();
    let body = json!({"model": cfg.ai_model, "messages": messages});
    let answer = post(&format!("{}/chat/completions", base(cfg, "https://api.openai.com/v1")), &headers, &body, dir, cancel)?;
    let choice = &answer["choices"][0];
    ensure!(choice["finish_reason"] != "length", "the answer was too long, ask for a smaller step");
    choice["message"]["content"].as_str().map(String::from).context("the API gave no answer")
}

/// The key goes into the configuration of curl, so nothing that could end the line there.
pub fn is_key(key: &str) -> bool {
    key.chars().all(|c| c.is_ascii_graphic() && !"\"\\".contains(c))
}

pub fn is_url(url: &str) -> bool {
    let rest = url.strip_prefix("https://").or(url.strip_prefix("http://"));
    rest.is_some_and(|r| !r.is_empty() && r.chars().all(|c| c.is_ascii_graphic() && !"{}[]\\\"".contains(c)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_step_is_found_in_any_answer() {
        let step = parse("Here:\n```json\n{\"message\": \"ok {}\", \"commands\": [{\"program\": \"helm\", \"args\": [\"list\"]}]}\n```").unwrap();
        assert_eq!((step.message.as_str(), step.commands[0].program.as_str()), ("ok {}", "helm"));
        assert!(parse("I cannot").unwrap_err().to_string().contains("I cannot"));
        assert!(parse("").is_err() && parse("} {").is_err());
    }

    #[test]
    fn a_failure_is_explained_once() {
        let failed = || Err(anyhow::anyhow!("claude is not installed"));
        assert_eq!(format!("{:#}", explain(failed(), "\n").unwrap_err()), "claude is not installed");
        assert!(format!("{:#}", explain(failed(), "no login").unwrap_err()).starts_with("no login: "));
    }

    #[test]
    fn reasons_to_stop_are_explained() {
        let answer = |reason| json!({"stop_reason": reason, "content": [{"type": "thinking", "thinking": ""}, {"type": "text", "text": "{}"}]});
        assert_eq!(anthropic_text(&answer("end_turn")).unwrap(), "{}");
        assert!(anthropic_text(&answer("refusal")).is_err() && anthropic_text(&answer("max_tokens")).is_err());
    }

    #[test]
    fn keys_and_addresses_cannot_carry_other_options() {
        assert!(is_key("sk-ant-api03_x.y") && is_key("") && !is_key("a\"\nurl = \"x") && !is_key("a b"));
        assert!(is_url("http://localhost:11434/v1") && !is_url("file:///etc/passwd") && !is_url("-K/x") && !is_url("https://a b"));
    }
}
