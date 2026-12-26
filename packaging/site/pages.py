"""MkDocs hook: pages made from README.md and CHANGELOG.md, so that no text is written twice."""

import re
from pathlib import Path

from mkdocs.structure.files import File

ROOT = Path(__file__).parents[2]
# For each language of the site: its README and Docs, and the sections taken from the README. A section that is gone stops
# the build.
LANGUAGES = {
    "en": ("README.md", "Docs/", "Home", "Highlights", "A closer look", "Development"),
    "uk": ("README.uk.md", "Docs/uk/", "Головна", "Можливості", "Погляньте ближче", "Розробка"),
}
# One for each line of "Highlights", in the same order.
ICONS = ["rocket-launch", "eye-check", "monitor-multiple", "server-network", "layers-triple", "dns", "database", "disc", "tag-check", "update", "robot"]


def section(readme, title):
    text = (ROOT / readme).read_text(encoding="utf-8")
    found = re.search(rf"^## {re.escape(title)}\n(.*?)(?=^## |\Z)", text, re.M | re.S)
    if not found:
        raise ValueError(f"{readme} has no section {title!r}")
    # Markdown inside HTML needs the attribute here, but not on GitHub.
    return found[1].strip().replace("<details>", "<details markdown>")


def home(readme, title, highlights, closer):
    icons = iter(ICONS)
    cards = re.sub(r"^- ", lambda _: f"- :material-{next(icons)}: ", section(readme, highlights), flags=re.M)
    return (
        f"---\ntemplate: home.html\ntitle: {title}\nhide: [navigation, toc]\n---\n\n"
        f'<div class="grid cards" markdown>\n\n{cards}\n\n</div>\n\n## {closer}\n\n{section(readme, closer)}\n'
    )


def changelog():
    text = (ROOT / "CHANGELOG.md").read_text(encoding="utf-8")
    return text if "\n## " in text else text + "\nNo version has been released yet.\n"


def readme_links(text, repo, docs):
    """Links as they are in the README, made right for a page of the site."""

    def fix(match):
        link = match[1]
        if link.startswith(docs):
            link = link.removeprefix(docs)
        elif link.startswith("Docs/images/"):
            link = link.removeprefix("Docs/")
        elif not link.startswith(("#", "http")):
            link = f"{repo}/blob/HEAD/{link}"
        return f"]({link})"

    return re.sub(r"\]\(([^)]+)\)", fix, text)


def on_files(files, config):
    readme, docs, title, highlights, closer, development = LANGUAGES[config.theme["language"]]
    pages = {
        "index.md": home(readme, title, highlights, closer),
        "changelog.md": changelog(),
        "development.md": f"# {development}\n\n{section(readme, development)}\n",
    }
    for name, text in pages.items():
        files.append(File.generated(config, name, content=readme_links(text, config.repo_url, docs)))
    # The languages share the pictures.
    for path in sorted((ROOT / "Docs/images").iterdir()):
        if not files.get_file_from_path(f"images/{path.name}"):
            files.append(File.generated(config, f"images/{path.name}", abs_src_path=str(path)))
    return files


def on_page_markdown(markdown, page, config, files):
    """Links from Docs to the pictures and to the rest of the repository."""
    root = "../" * LANGUAGES[config.theme["language"]][1].count("/")
    markdown = markdown.replace("](../images/", "](images/")
    return re.sub(rf"\]\({re.escape(root)}([^)]+)\)", rf"]({config.repo_url}/blob/HEAD/\1)", markdown)


def on_page_context(context, page, config, nav):
    """The language menu leads to the same page: the files have the same names in both languages."""
    for language in config.extra["alternate"]:
        language["link"] = language.setdefault("home", language["link"]) + page.url
