//! What mkctl is and where it lives: its documentation, source code and stars on GitHub.
use crate::github;
use anyhow::{Context, Result};
use serde_json::Value;
use std::process::{Command, Stdio};

pub const SOURCE: &str = concat!("https://github.com/", env!("MKCTL_REPO"));
pub const LICENSE: &str = env!("CARGO_PKG_LICENSE");
pub const TEXT: &str = "Creates and manages a local Kubernetes cluster with minikube: nodes, images, addons, storage and DNS, \
from a window, a terminal or scripts. An AI assistant helps, and asks before it changes anything.";

/// GitHub Pages of the repository.
pub fn docs() -> String {
    let (owner, name) = env!("MKCTL_REPO").split_once('/').unwrap_or_default();
    format!("https://{owner}.github.io/{name}/")
}

pub fn stars() -> Result<u64> {
    let repo: Value = serde_json::from_str(&github::get(concat!("repos/", env!("MKCTL_REPO")))?)?;
    repo["stargazers_count"].as_u64().context("GitHub did not say how many stars there are")
}

/// Shows a page in the browser of the user.
pub fn open(url: &str) -> Result<()> {
    let mut cmd = Command::new("xdg-open");
    // A browser may write into the terminal of the text interface.
    cmd.arg(url).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let mut child = cmd.spawn().with_context(|| format!("cannot start a browser, open {url} yourself"))?;
    std::thread::spawn(move || child.wait());
    Ok(())
}
