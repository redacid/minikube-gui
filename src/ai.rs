//! Models behind the assistant: Claude Code or Codex on this computer, the API of Anthropic, or one compatible with OpenAI.
use crate::assistant::{Step, run};
use crate::config::Config;
use crate::picture::Picture;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

pub const PROVIDERS: [&str; 4] = ["claude", "codex", "anthropic", "openai"];
const ANTHROPIC_MODEL: &str = "claude-opus-5-6";
const TIME: Duration = Duration::from_secs(15 * 60);
/// For a list of models, which costs the provider no thinking.
const LIST_TIME: Duration = Duration::from_secs(40);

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

/// Gets the message of the answer as far as it is written.
pub type Say<'a> = &'a (dyn Fn(String) + Sync);

/// What the user or the model said.
#[derive(Clone, Default)]
pub struct Turn {
    pub text: String,
    /// With their numbers in the conversation, by which the text names them.
    pub pictures: Vec<(usize, Picture)>,
}

/// Tokens of the requests, as the provider counted them.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct Usage {
    /// All that was sent, also what came from the cache.
    pub sent: u64,
    pub cached: u64,
    pub received: u64,
}

impl Usage {
    pub fn add(&mut self, other: Usage) {
        self.sent += other.sent;
        self.cached += other.cached;
        self.received += other.received;
    }

    /// Nothing if the provider did not say.
    pub fn text(&self) -> String {
        let short = |n: u64| if n < 1000 { n.to_string() } else { format!("{:.1}k", n as f64 / 1000.0) };
        match self.sent {
            0 => String::new(),
            sent => format!("{} tokens sent, {}% from the cache, {} received", short(sent), self.cached * 100 / sent, short(self.received)),
        }
    }

    /// Anthropic counts what goes through the cache apart. The parts of a stream repeat the numbers, the last are the final ones.
    fn anthropic<'a>(parts: impl Iterator<Item = &'a Value>) -> Self {
        let (mut new, mut wrote, mut cached, mut received) = (0, 0, 0, 0);
        for usage in parts {
            let set = |n: &mut u64, key: &str| *n = usage[key].as_u64().unwrap_or(*n);
            set(&mut new, "input_tokens");
            set(&mut wrote, "cache_creation_input_tokens");
            set(&mut cached, "cache_read_input_tokens");
            set(&mut received, "output_tokens");
        }
        Self { sent: new + wrote + cached, cached, received }
    }
}

/// Asks for the next step. `history` is by turns the user and the model, the user first and last.
pub fn ask(cfg: &Config, system: &str, history: &[Turn], cancel: &AtomicBool, say: Say) -> Result<(Step, Usage)> {
    let dir = TempDir::new()?;
    let (text, usage) = match cfg.ai_provider.as_str() {
        "claude" => claude(cfg, system, history, &dir.0, cancel, say)?,
        "codex" => codex(cfg, system, history, &dir.0, cancel)?,
        "anthropic" => anthropic(cfg, system, history, &dir.0, cancel, say)?,
        _ => openai(cfg, system, history, &dir.0, cancel, say)?,
    };
    Ok((parse(&text)?, usage))
}

/// Takes the JSON object out of the answer: some models put words or a code block around it.
pub fn parse(text: &str) -> Result<Step> {
    let (Some(from), Some(to)) = (text.find('{'), text.rfind('}')) else {
        ensure!(!text.trim().is_empty(), "the model gave an empty answer");
        bail!("the model did not answer in the agreed form: {}", text.trim().chars().take(300).collect::<String>());
    };
    serde_json::from_str(text.get(from..=to).unwrap_or_default()).context("the model did not answer in the agreed form, try again")
}

/// The message in an answer that is not complete yet.
fn written(text: &str) -> Option<String> {
    const KEY: &str = "\"message\"";
    let rest = &text[text.find(KEY)? + KEY.len()..];
    let rest = rest.trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
    let mut escaped = false;
    let end = rest.find(|c| {
        let end = c == '"' && !escaped;
        escaped = c == '\\' && !escaped;
        end
    });
    let mut part = &rest[..end.unwrap_or(rest.len())];
    // An escape can be cut in the middle, at most a pair of `\uXXXX`.
    for _ in 0..12 {
        if let Ok(message) = serde_json::from_str::<String>(&format!("\"{part}\"")) {
            return Some(message);
        }
        part = &part[..part.char_indices().next_back()?.0];
    }
    None
}

/// Puts the pieces of an answer together while they arrive.
struct Pieces<'a> {
    text: Mutex<String>,
    say: Say<'a>,
}

impl<'a> Pieces<'a> {
    fn new(say: Say<'a>) -> Self {
        Self { text: Mutex::default(), say }
    }

    fn add(&self, piece: &str) {
        let mut text = self.text.lock().unwrap_or_else(|e| e.into_inner());
        text.push_str(piece);
        if let Some(message) = written(&text) {
            (self.say)(message);
        }
    }

    fn restart(&self) {
        self.text.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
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

/// The agents take one message, not a list of turns. Later requests only add to the end, for the cache of the provider.
fn transcript(history: &[Turn]) -> Vec<String> {
    let turn = |(i, turn): (usize, &Turn)| {
        // No line break at the end: Claude Code cuts it off, and only there, so the next request would not begin the same.
        let before = if i == 0 { "The conversation so far. Give the next answer of the assistant.\n\n" } else { "\n" };
        format!("{before}<{0}>\n{1}\n</{0}>", if i % 2 == 0 { "user" } else { "assistant" }, turn.text)
    };
    history.iter().enumerate().map(turn).collect()
}

/// Each turn is a block of its own: the cache works by whole blocks.
fn claude_content(history: &[Turn]) -> Vec<Value> {
    let text = |text: String| json!({"type": "text", "text": text});
    let turns = transcript(history).into_iter().zip(history);
    turns.flat_map(|(words, turn)| match content("", turn.pictures.iter(), anthropic_picture) {
        Value::Array(mut blocks) => {
            blocks.pop();
            blocks.push(text(words));
            blocks
        }
        _ => vec![text(words)],
    }).collect()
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
fn output(cmd: Command, input: &str, time: Duration, cancel: &AtomicBool, seen: &(dyn Fn(&str) + Sync)) -> (String, Result<()>) {
    let lines = Mutex::new(String::new());
    let result = run(cmd, Some(input), true, time, cancel, &|line| {
        seen(&line);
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
fn claude(cfg: &Config, system: &str, history: &[Turn], dir: &Path, cancel: &AtomicBool, say: Say) -> Result<(String, Usage)> {
    let mut cmd = agent("claude");
    cmd.current_dir(dir).args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--include-partial-messages", "--tools", "", "--strict-mcp-config", "--setting-sources", ""]);
    cmd.args(["--no-session-persistence", "--system-prompt", system, "--json-schema", &schema().to_string()]);
    if !cfg.ai_model.is_empty() {
        cmd.args(["--model", &cfg.ai_model]);
    }
    let pieces = Pieces::new(say);
    let input = json!({"type": "user", "message": {"role": "user", "content": claude_content(history)}});
    let (out, result) = output(cmd, &format!("{input}\n"), TIME, cancel, &|line| {
        let event = &serde_json::from_str::<Value>(line).unwrap_or_default()["event"];
        match event["type"].as_str() {
            // The answer is the input of a tool. It comes again if it did not have the agreed form.
            Some("content_block_start") => pieces.restart(),
            Some("content_block_delta") => pieces.add(event["delta"]["partial_json"].as_str().or(event["delta"]["text"].as_str()).unwrap_or_default()),
            _ => {}
        }
    });
    let answer = out.lines().find_map(|l| serde_json::from_str::<Value>(l).ok().filter(|v| v["type"] == "result"));
    let Some(answer) = answer else {
        let out: String = out.lines().filter(|l| !l.starts_with('{')).map(|l| format!("{l}\n")).collect();
        explain(result, &out)?;
        bail!("Claude Code gave no answer: {}", last_lines(&out));
    };
    if answer["is_error"] == true {
        bail!("Claude Code: {}", answer["result"].as_str().unwrap_or("unknown error"));
    }
    let text = match &answer["structured_output"] {
        Value::Null => answer["result"].as_str().unwrap_or_default().into(),
        step => step.to_string(),
    };
    Ok((text, Usage::anthropic(std::iter::once(&answer["usage"]))))
}

/// What Codex adds to every request and the assistant has no use for, also the skills of the user. Unknown names do no harm.
const CODEX_OFF: [&str; 7] = [
    "web_search=\"disabled\"", "features.image_generation=false", "features.goals=false", "skills.include_instructions=false",
    "include_environment_context=false", "include_permissions_instructions=false", "include_apps_instructions=false",
];

fn codex(cfg: &Config, system: &str, history: &[Turn], dir: &Path, cancel: &AtomicBool) -> Result<(String, Usage)> {
    let (form, answer, role) = (dir.join("schema.json"), dir.join("answer"), dir.join("role.md"));
    std::fs::write(&form, schema().to_string())?;
    // In place of its long instructions for programming. Ours stay in the message, where every version of Codex reads them.
    std::fs::write(&role, "Follow the instructions at the beginning of the message.")?;
    let mut cmd = agent("codex");
    // Codex names the folder at the beginning of the request: another one each time would leave nothing to the cache.
    cmd.current_dir("/").args(["exec", "--json", "--skip-git-repo-check", "--ephemeral", "--ignore-user-config", "--ignore-rules", "--sandbox", "read-only"]);
    cmd.args(["--disable", "shell_tool", "--disable", "apps", "--disable", "plugins", "--color", "never", "--output-schema"]).arg(form).arg("--output-last-message").arg(&answer);
    cmd.arg("-c").arg(format!("model_instructions_file={}", json!(role)));
    CODEX_OFF.iter().for_each(|off| _ = cmd.args(["-c", off]));
    if !cfg.ai_model.is_empty() {
        cmd.args(["--model", &cfg.ai_model]);
    }
    for (n, picture) in history.iter().flat_map(|t| &t.pictures) {
        let file = dir.join(format!("picture-{n}.{}", picture.extension()));
        std::fs::write(&file, &*picture.data)?;
        cmd.arg(format!("--image={}", file.display()));
    }
    cmd.args(["--", "-"]);
    let (out, result) = output(cmd, &format!("{system}\n\n{}", transcript(history).concat()), TIME, cancel, &|_| ());
    let (said, usage) = codex_events(&out);
    explain(result, &said)?;
    Ok((std::fs::read_to_string(answer).context("Codex gave no answer")?, usage))
}

/// What went wrong, in words, and the tokens.
fn codex_events(out: &str) -> (String, Usage) {
    let (mut said, mut usage) = (vec![], Usage::default());
    for line in out.lines() {
        let Some(event) = serde_json::from_str::<Value>(line).ok().filter(Value::is_object) else {
            said.push(line.to_string());
            continue;
        };
        let count = |key: &str| event["usage"][key].as_u64().unwrap_or_default();
        usage.add(Usage { sent: count("input_tokens"), cached: count("cached_input_tokens"), received: count("output_tokens") });
        if let Some(error) = event["message"].as_str().filter(|_| event["type"] == "error").or(event["error"]["message"].as_str()) {
            // It can be the whole answer of the API.
            let answer: Value = serde_json::from_str(error).unwrap_or_default();
            said.push(answer["error"]["message"].as_str().unwrap_or(error).into());
        }
    }
    // An error is reported twice.
    said.dedup();
    (said.join("\n"), usage)
}

/// Sends JSON with curl and gives the events of the answer. `piece` finds the new text in one.
/// The body goes through a private file.
fn post(url: &str, headers: &[String], body: &Value, dir: &Path, cancel: &AtomicBool, piece: fn(&Value) -> &str, say: Say) -> Result<Vec<Value>> {
    let file = dir.join("body.json");
    std::fs::write(&file, body.to_string())?;
    let mut cmd = Command::new("curl");
    cmd.args(["-N", "-H", "content-type: application/json", "--data-binary"]).arg(format!("@{}", file.display()));
    let pieces = Pieces::new(say);
    let text = fetch(cmd, url, headers, TIME, cancel, &|line| {
        if let Some(event) = event(line) {
            pieces.add(piece(&event));
        }
    })?;
    events(&text)
}

fn event(line: &str) -> Option<Value> {
    serde_json::from_str(line.strip_prefix("data:")?).ok()
}

/// A server that cannot stream sends the whole answer, which counts as one event.
fn events(text: &str) -> Result<Vec<Value>> {
    let events: Vec<_> = text.lines().filter_map(event).collect();
    if let Some(error) = events.iter().map(|e| &e["error"]).find(|e| !e.is_null()) {
        bail!("the API broke off the answer: {}", error["message"].as_str().map_or_else(|| error.to_string(), String::from));
    }
    if events.is_empty() { Ok(vec![whole(text)?]) } else { Ok(events) }
}

fn whole(text: &str) -> Result<Value> {
    let answer: Value = serde_json::from_str(text).unwrap_or_default();
    ensure!(answer.is_object(), "the API did not answer with JSON: {}", last_lines(text));
    Ok(answer)
}

fn request(cmd: Command, url: &str, headers: &[String], time: Duration, cancel: &AtomicBool) -> Result<Value> {
    whole(&fetch(cmd, url, headers, time, cancel, &|_| ())?)
}

/// Runs a prepared curl. The key goes through stdin.
fn fetch(mut cmd: Command, url: &str, headers: &[String], time: Duration, cancel: &AtomicBool, seen: &(dyn Fn(&str) + Sync)) -> Result<String> {
    cmd.args(["-sS", "--max-time", &time.as_secs().to_string(), "-K", "-", "-w", "\n%{http_code}", url]);
    let headers: String = headers.iter().map(|h| format!("header = \"{h}\"\n")).collect();
    let (out, result) = output(cmd, &headers, time, cancel, seen);
    explain(result, &out)?;
    let (text, status) = out.trim_end().rsplit_once('\n').context("the API gave no answer")?;
    if status != "200" {
        let answer: Value = serde_json::from_str(text).unwrap_or_default();
        let why = answer["error"]["message"].as_str().or(answer["error"].as_str()).map_or_else(|| last_lines(text), String::from);
        let advice = if status == "401" { ". Check the key in the settings, on the Assistant tab" } else { "" };
        bail!("the API answered with the error {status}: {why}{advice}");
    }
    Ok(text.into())
}

fn base<'a>(cfg: &'a Config, default: &'a str) -> &'a str {
    if cfg.ai_url.is_empty() { default } else { cfg.ai_url.trim_end_matches('/') }
}

fn anthropic_headers(cfg: &Config) -> Result<Vec<String>> {
    ensure!(!cfg.ai_key.is_empty(), "the Anthropic API needs a key: add it in the settings, on the Assistant tab");
    Ok(vec![format!("x-api-key: {}", cfg.ai_key), "anthropic-version: 2023-06-01".into()])
}

/// Servers on this computer need no key.
fn openai_headers(cfg: &Config) -> Vec<String> {
    Some(&cfg.ai_key).filter(|k| !k.is_empty()).map(|k| format!("authorization: Bearer {k}")).into_iter().collect()
}

fn anthropic_picture(picture: &Picture) -> Value {
    json!({"type": "image", "source": {"type": "base64", "media_type": picture.mime(), "data": picture.base64()}})
}

fn openai_picture(picture: &Picture) -> Value {
    json!({"type": "image_url", "image_url": {"url": format!("data:{};base64,{}", picture.mime(), picture.base64())}})
}

/// The text, or a list with the pictures before it.
fn content<'a>(text: &str, pictures: impl Iterator<Item = &'a (usize, Picture)>, block: fn(&Picture) -> Value) -> Value {
    let mut blocks: Vec<_> = pictures.flat_map(|(n, p)| [json!({"type": "text", "text": format!("Picture {n}:")}), block(p)]).collect();
    if blocks.is_empty() {
        return text.into();
    }
    blocks.push(json!({"type": "text", "text": text}));
    blocks.into()
}

fn turns(history: &[Turn], block: fn(&Picture) -> Value) -> Vec<Value> {
    let role = |i| if i % 2 == 0 { "user" } else { "assistant" };
    history.iter().enumerate().map(|(i, t)| json!({"role": role(i), "content": content(&t.text, t.pictures.iter(), block)})).collect()
}

fn anthropic(cfg: &Config, system: &str, history: &[Turn], dir: &Path, cancel: &AtomicBool, say: Say) -> Result<(String, Usage)> {
    let mut headers = anthropic_headers(cfg)?;
    let model = if cfg.ai_model.is_empty() { ANTHROPIC_MODEL } else { &cfg.ai_model };
    let mut body = json!({
        "model": model,
        "max_tokens": 16000,
        "stream": true,
        "system": system,
        "messages": turns(history, anthropic_picture),
        "cache_control": {"type": "ephemeral"},
        "output_config": {"format": {"type": "json_schema", "schema": schema()}},
    });
    // Another model answers when this one refuses by mistake. Only for the model known to have it.
    if model == ANTHROPIC_MODEL {
        headers.push("anthropic-beta: server-side-fallback-2026-07-01".into());
        body["fallbacks"] = "default".into();
    }
    let url = format!("{}/v1/messages", base(cfg, "https://api.anthropic.com"));
    let events = post(&url, &headers, &body, dir, cancel, anthropic_piece, say)?;
    let usage = Usage::anthropic(events.iter().flat_map(|e| [&e["message"]["usage"], &e["usage"]]));
    Ok((anthropic_text(&events)?, usage))
}

fn anthropic_piece(event: &Value) -> &str {
    event["delta"]["text"].as_str().unwrap_or_default()
}

fn anthropic_text(events: &[Value]) -> Result<String> {
    match events.iter().find_map(|e| e["delta"]["stop_reason"].as_str().or(e["stop_reason"].as_str())) {
        Some("refusal") => bail!("the model refused to answer this"),
        Some("max_tokens") => bail!("the answer was too long, ask for a smaller step"),
        Some("model_context_window_exceeded") => bail!("the conversation is too long, start a new one"),
        Some("schema_enforcement_failed") => bail!("the model did not answer in the agreed form, try again"),
        _ => {}
    }
    let Some(blocks) = events.iter().find_map(|e| e["content"].as_array()) else {
        return Ok(events.iter().map(anthropic_piece).collect());
    };
    Ok(blocks.iter().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect())
}

/// Only what every compatible server knows; the form of the answer is in the instructions.
fn openai(cfg: &Config, system: &str, history: &[Turn], dir: &Path, cancel: &AtomicBool, say: Say) -> Result<(String, Usage)> {
    ensure!(!cfg.ai_model.is_empty(), "choose the model in the settings, on the Assistant tab");
    let mut messages = vec![json!({"role": "system", "content": system})];
    messages.extend(turns(history, openai_picture));
    let mut body = json!({"model": cfg.ai_model, "messages": messages, "stream": true});
    if cfg.ai_url.is_empty() {
        // Not every compatible server knows it.
        body["stream_options"] = json!({"include_usage": true});
    }
    let url = format!("{}/chat/completions", base(cfg, "https://api.openai.com/v1"));
    let events = post(&url, &openai_headers(cfg), &body, dir, cancel, openai_piece, say)?;
    Ok((openai_text(&events)?, openai_usage(&events)))
}

/// Some servers repeat it in every event: the last one counts.
fn openai_usage(events: &[Value]) -> Usage {
    let Some(usage) = events.iter().rev().map(|e| &e["usage"]).find(|u| u["prompt_tokens"].is_u64()) else { return Usage::default() };
    let count = |n: &Value| n.as_u64().unwrap_or_default();
    Usage { sent: count(&usage["prompt_tokens"]), cached: count(&usage["prompt_tokens_details"]["cached_tokens"]), received: count(&usage["completion_tokens"]) }
}

fn openai_piece(event: &Value) -> &str {
    let choice = &event["choices"][0];
    choice["delta"]["content"].as_str().or(choice["message"]["content"].as_str()).unwrap_or_default()
}

fn openai_text(events: &[Value]) -> Result<String> {
    ensure!(events.iter().all(|e| e["choices"][0]["finish_reason"] != "length"), "the answer was too long, ask for a smaller step");
    Ok(events.iter().map(openai_piece).collect())
}

/// A model to choose. The empty name stands for the default of the provider.
#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    pub id: String,
    pub about: String,
}

impl Model {
    pub fn line(&self) -> String {
        let id = if self.id.is_empty() { "default" } else { &self.id };
        if self.about.is_empty() { id.into() } else { format!("{id}: {}", self.about) }
    }
}

/// Asks the provider which models it has. No model is used for that.
pub fn models(cfg: &Config) -> Result<Vec<Model>> {
    let (dir, cancel) = (TempDir::new()?, AtomicBool::new(false));
    let list = match cfg.ai_provider.as_str() {
        "claude" => {
            // The greeting of the protocol the programs around Claude Code use.
            let hello = r#"{"type":"control_request","request_id":"1","request":{"subtype":"initialize"}}"#;
            let mut cmd = agent("claude");
            cmd.current_dir(&dir.0).args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose"]);
            cmd.args(["--tools", "", "--strict-mcp-config", "--setting-sources", "", "--no-session-persistence"]);
            let (out, result) = output(cmd, &format!("{hello}\n"), LIST_TIME, &cancel, &|_| ());
            let answer = out.lines().find_map(|l| serde_json::from_str::<Value>(l).ok().filter(|v| v["type"] == "control_response"));
            if answer.is_none() {
                explain(result, &out)?;
            }
            claude_models(&answer.unwrap_or_default())
        }
        "codex" => {
            let mut cmd = agent("codex");
            cmd.current_dir(&dir.0).args(["debug", "models"]);
            let (out, result) = output(cmd, "", LIST_TIME, &cancel, &|_| ());
            explain(result, &out)?;
            let json = out.find('{').zip(out.rfind('}')).and_then(|(from, to)| out.get(from..=to)).unwrap_or_default();
            codex_models(&serde_json::from_str(json).unwrap_or_default())
        }
        "anthropic" => {
            let url = format!("{}/v1/models?limit=1000", base(cfg, "https://api.anthropic.com"));
            let answer = request(Command::new("curl"), &url, &anthropic_headers(cfg)?, LIST_TIME, &cancel)?;
            let default = Model { id: String::new(), about: ANTHROPIC_MODEL.into() };
            [vec![default], api_models(&answer)].concat()
        }
        _ => {
            let url = format!("{}/models", base(cfg, "https://api.openai.com/v1"));
            api_models(&request(Command::new("curl"), &url, &openai_headers(cfg), LIST_TIME, &cancel)?)
        }
    };
    // The names become an argument and are shown in a terminal.
    let usable = |id: &str| !id.starts_with('-') && id.chars().all(|c| c.is_ascii_graphic());
    let mut list: Vec<_> = list.into_iter().filter(|m| usable(&m.id)).collect();
    list.iter_mut().for_each(|m| m.about.retain(|c| !c.is_control()));
    ensure!(list.iter().any(|m| !m.id.is_empty()), "the provider named no models");
    Ok(list)
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().into()
}

fn claude_models(answer: &Value) -> Vec<Model> {
    let models = answer["response"]["response"]["models"].as_array().into_iter().flatten();
    let model = |m: &Value| match m["value"].as_str() {
        Some("default") => Model { id: String::new(), about: text(&m["description"]) },
        _ => Model { id: text(&m["value"]), about: format!("{}, {}", text(&m["displayName"]), text(&m["description"])) },
    };
    models.filter(|m| m["value"].is_string()).map(model).collect()
}

fn codex_models(answer: &Value) -> Vec<Model> {
    let models = answer["models"].as_array().into_iter().flatten().filter(|m| m["visibility"] == "list" && m["slug"].is_string());
    let default = Model { id: String::new(), about: "Codex chooses".into() };
    [default].into_iter().chain(models.map(|m| Model { id: text(&m["slug"]), about: text(&m["description"]) })).collect()
}

/// Anthropic and OpenAI answer alike. The newest come first, as far as the server tells the time.
fn api_models(answer: &Value) -> Vec<Model> {
    let mut models: Vec<_> = answer["data"].as_array().into_iter().flatten().filter(|m| m["id"].is_string()).collect();
    models.sort_by_key(|m| std::cmp::Reverse(m["created"].as_i64()));
    models.iter().map(|m| Model { id: text(&m["id"]), about: text(&m["display_name"]) }).collect()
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
        let answer = |reason| [json!({"stop_reason": reason, "content": [{"type": "thinking", "thinking": ""}, {"type": "text", "text": "{}"}]})];
        assert_eq!(anthropic_text(&answer("end_turn")).unwrap(), "{}");
        assert!(anthropic_text(&answer("refusal")).is_err() && anthropic_text(&answer("max_tokens")).is_err());
    }

    #[test]
    fn a_message_is_read_while_it_is_written() {
        let full = r#"{"message": "a \"b\"\n\ud83d\ude00 c\\", "commands": []}"#;
        assert_eq!(written(full).unwrap(), "a \"b\"\n😀 c\\");
        let mut last = String::new();
        for end in 13..full.len() {
            let now = written(&full[..end]).unwrap();
            assert!(now.starts_with(&last), "{now:?} after {last:?}");
            last = now;
        }
        assert!(written(r#"{"mess"#).is_none() && written(r#"{"commands": [{"args": ["message", "x"]}]"#).is_none());
    }

    #[test]
    fn a_stream_is_put_together() {
        let text = |events: &str, read: fn(&[Value]) -> Result<String>| super::events(events).and_then(|e| read(&e));
        let anthropic = "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"stop_reason\":null,\"content\":[]}}\n\n\
data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"hm\"}}\n\
data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"{\"}}\n\
data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"}\"}}\n";
        assert_eq!(text(anthropic, anthropic_text).unwrap(), "{}");
        let refused = format!("{anthropic}data: {{\"type\":\"message_delta\",\"delta\":{{\"stop_reason\":\"refusal\"}}}}\n");
        assert!(text(&refused, anthropic_text).unwrap_err().to_string().contains("refused"));
        let broken = format!("{anthropic}data: {{\"type\":\"error\",\"error\":{{\"message\":\"Overloaded\"}}}}\n");
        assert!(text(&broken, anthropic_text).unwrap_err().to_string().contains("Overloaded"));
        let openai = "data: {\"choices\":[{\"delta\":{\"role\":\"assistant\",\"content\":\"{\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{\"content\":\"}\"},\"finish_reason\":\"stop\"}]}\n\ndata: {\"choices\":[],\"usage\":{}}\n\ndata: [DONE]\n";
        assert_eq!(text(openai, openai_text).unwrap(), "{}");
        assert_eq!(text(r#"{"choices":[{"message":{"content":"{}"},"finish_reason":"stop"}]}"#, openai_text).unwrap(), "{}");
        assert!(text(r#"{"choices":[{"message":{"content":"{"},"finish_reason":"length"}]}"#, openai_text).is_err());
        assert!(super::events("<html>").is_err());
    }

    #[test]
    fn tokens_are_counted_for_every_provider() {
        let stream = [
            json!({"message": {"usage": {"input_tokens": 5, "cache_creation_input_tokens": 100, "cache_read_input_tokens": 900, "output_tokens": 1}}}),
            json!({"usage": {"output_tokens": 40}}),
        ];
        let usage = Usage::anthropic(stream.iter().flat_map(|e| [&e["message"]["usage"], &e["usage"]]));
        assert_eq!(usage, Usage { sent: 1005, cached: 900, received: 40 });
        assert_eq!(usage.text(), "1.0k tokens sent, 89% from the cache, 40 received");
        let usage = openai_usage(&[json!({"usage": {"prompt_tokens": 10, "completion_tokens": 2}}), json!({"usage": null})]);
        assert_eq!(usage, Usage { sent: 10, cached: 0, received: 2 });
        assert_eq!(openai_usage(&[json!({})]).text(), "");
        let out = "{\"type\":\"error\",\"message\":\"{\\\"error\\\":{\\\"message\\\":\\\"no such model\\\"}}\"}\n{\"type\":\"turn.failed\",\"error\":{\"message\":\"no such model\"}}\n\
            {\"type\":\"turn.completed\",\"usage\":{\"input_tokens\":7,\"cached_input_tokens\":4,\"output_tokens\":1}}\nnot signed in";
        assert_eq!(codex_events(out), ("no such model\nnot signed in".into(), Usage { sent: 7, cached: 4, received: 1 }));
    }

    #[test]
    fn a_longer_conversation_begins_like_the_shorter_one() {
        let turn = |text: &str, pictures| Turn { text: text.into(), pictures };
        let picture = Picture { name: "a".into(), data: b"foo".to_vec().into() };
        let history = [turn("why", vec![]), turn("so", vec![]), turn("and this", vec![(1, picture)])];
        let (short, long) = (claude_content(&history[..1]), claude_content(&history));
        assert_eq!(short[..], long[..1]);
        assert_eq!((long.len(), &long[2]["text"], &long[3]["type"]), (5, &json!("Picture 1:"), &json!("image")));
        assert_eq!(long[4]["text"], "\n<user>\nand this\n</user>");
        assert!(transcript(&history).concat().starts_with(&transcript(&history[..1]).concat()));
    }

    #[test]
    fn pictures_go_with_their_turn() {
        let picture = Picture { name: "a".into(), data: b"foo".to_vec().into() };
        let history = [Turn { text: "see".into(), pictures: vec![(1, picture)] }, Turn { text: "ok".into(), ..Default::default() }];
        let sent = turns(&history, anthropic_picture);
        assert_eq!(sent[0]["content"][0]["text"], "Picture 1:");
        assert_eq!(sent[0]["content"][1]["source"], json!({"type": "base64", "media_type": "image/jpeg", "data": "Zm9v"}));
        assert_eq!((&sent[0]["content"][2]["text"], &sent[1]["content"]), (&json!("see"), &json!("ok")));
        assert_eq!(turns(&history, openai_picture)[0]["content"][1]["image_url"]["url"], "data:image/jpeg;base64,Zm9v");
    }

    #[test]
    fn models_are_read_from_every_provider() {
        let lines = |models: Vec<Model>| models.iter().map(Model::line).collect::<Vec<_>>();
        let claude = json!({"response": {"response": {"models": [
            {"value": "default", "displayName": "Default", "description": "Opus, best for most"},
            {"value": "haiku", "displayName": "Haiku 5.5", "description": "Fastest"},
        ]}}});
        assert_eq!(lines(claude_models(&claude)), ["default: Opus, best for most", "haiku: Haiku 5.5, Fastest"]);
        let codex = json!({"models": [
            {"slug": "gpt-a", "description": "Efficient", "visibility": "list"},
            {"slug": "review", "description": "Internal", "visibility": "hide"},
        ]});
        assert_eq!(lines(codex_models(&codex)), ["default: Codex chooses", "gpt-a: Efficient"]);
        let openai = json!({"data": [{"id": "old", "created": 1}, {"id": "new", "created": 2}, {"id": "unknown"}]});
        assert_eq!(lines(api_models(&openai)), ["new", "old", "unknown"]);
        let anthropic = json!({"data": [{"id": "claude-b", "display_name": "B"}, {"id": "claude-a", "display_name": "A"}]});
        assert_eq!(lines(api_models(&anthropic)), ["claude-b: B", "claude-a: A"]);
        assert!(claude_models(&Value::Null).is_empty() && api_models(&Value::Null).is_empty());
    }

    #[test]
    fn keys_and_addresses_cannot_carry_other_options() {
        assert!(is_key("sk-ant-api03_x.y") && is_key("") && !is_key("a\"\nurl = \"x") && !is_key("a b"));
        assert!(is_url("http://localhost:11434/v1") && !is_url("file:///etc/passwd") && !is_url("-K/x") && !is_url("https://a b"));
    }
}
