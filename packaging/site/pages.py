"""MkDocs hook: pages made from README.md and CHANGELOG.md, so that no text is written twice."""

import re
from pathlib import Path

from mkdocs.structure.files import File

ROOT = Path(__file__).parents[2]
# Sections of README.md on each page. A section that is gone stops the build.
PAGES = {
    "start.md": ("Get started", ["Install", "Quick start", "Commands", "Troubleshooting"]),
    "development.md": ("Development", ["Development"]),
}
# One for each line of "Highlights", in the same order.
ICONS = ["rocket-launch", "eye-check", "monitor-multiple", "server-network", "layers-triple", "dns", "database", "tag-check"]


def section(title):
    text = (ROOT / "README.md").read_text(encoding="utf-8")
    found = re.search(rf"^## {re.escape(title)}\n(.*?)(?=^## |\Z)", text, re.M | re.S)
    if not found:
        raise ValueError(f"README.md has no section {title!r}")
    # Markdown inside HTML needs the attribute here, but not on GitHub.
    return found[1].strip().replace("<details>", "<details markdown>")


def home():
    icons = iter(ICONS)
    cards = re.sub(r"^- ", lambda _: f"- :material-{next(icons)}: ", section("Highlights"), flags=re.M)
    return (
        "---\ntemplate: home.html\ntitle: Home\nhide: [navigation, toc]\n---\n\n"
        f'<div class="grid cards" markdown>\n\n{cards}\n\n</div>\n\n## A closer look\n\n{section("A closer look")}\n'
    )


def changelog():
    text = (ROOT / "CHANGELOG.md").read_text(encoding="utf-8")
    return text if "\n## " in text else text + "\nNo version has been released yet.\n"


def readme_links(text, repo):
    """Links as they are in README.md, made right for a page of the site."""

    def fix(match):
        link = match[1]
        if link.startswith("Docs/"):
            link = link.removeprefix("Docs/")
        elif link == "#build-a-package":
            link = "development.md" + link
        elif not link.startswith(("#", "http")):
            link = f"{repo}/blob/HEAD/{link}"
        return f"]({link})"

    return re.sub(r"\]\(([^)]+)\)", fix, text)


def on_files(files, config):
    pages = {"index.md": home(), "changelog.md": changelog()}
    for name, (title, sections) in PAGES.items():
        # The only section of a page needs no heading of its own.
        parts = [section(s) if s == title else f"## {s}\n\n{section(s)}" for s in sections]
        pages[name] = f"# {title}\n\n" + "\n\n".join(parts) + "\n"
    for name, text in pages.items():
        files.append(File.generated(config, name, content=readme_links(text, config.repo_url)))
    return files


def on_page_markdown(markdown, page, config, files):
    """Links from Docs to the rest of the repository."""
    markdown = markdown.replace("[README](../README.md)", "[Get started](start.md)")
    return re.sub(r"\]\(\.\./([^)]+)\)", rf"]({config.repo_url}/blob/HEAD/\1)", markdown)
