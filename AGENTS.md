# Guide for coding agents

`mkctl` is one Rust binary that manages a local minikube cluster. [README.md](README.md) says what it does for the user.
This file says how the code is built and what must not break.

## Safety

The commands act on the developer's real cluster and computer.

- Do not run these without being asked: `deploy`, `start`, `stop`, `destroy`, `node add`, `node remove`, `addons`,
  `storage`, `metrics`, `dns`, `token`, `disk-extend`, `install`, `update`, and `image` with anything but `list`. The same goes for
  `minikube` and `kubectl` commands that change something.
- `ask` sends data to an AI provider and costs money: run it only to test the assistant, with a temporary cluster.
- Safe to run: `status`, `config`, `node list`, `image list`, `addons --list`, `storage --list`, `install --list`, `update --check`, `versions`, `about`, `--help`.
- To test cluster changes, use a separate profile through `--config FILE`, and delete it afterwards. Compare
  `~/.minikube/profiles/minikube/config.json` before and after. Do not run `dns` for a test profile: it changes the host.
- `make release`, `make push-tag` and pushing a `v*` tag publish a release: only when asked. Try them in a clone with a local
  remote.
- To test `install`, use `--dir` with a temporary folder.
- `.env` and `sa-token.txt` hold secrets. Do not print or commit them.
- `~/.config/mkctl/config.toml` belongs to the user. Tests must write elsewhere.

## Commands

```sh
make check                            # clippy with warnings as errors, then tests; run before finishing
cargo test NAME                       # one test
make dev ARGS="node list"             # run a debug build
make packages                         # deb and rpm
make site                             # README.md and Docs as a site in both languages; fails on a broken link
```

Tests need no cluster, network or display.

## Structure

The interfaces only choose an `Action`. `ops::execute` carries it out, the same way for all three.

```text
main.rs (CLI) ─────────────────────┐
tui.rs (ratatui) ─┐                ├─> ops::execute(Action, &Config, &Runner) ─> minikube, kubectl, ...
gui.rs (egui) ────┴─> session.rs ──┘                                          └─> mkctl root ... (as root)
```

| File | Contents |
|---|---|
| `src/ops.rs` | `Action`, its titles and confirmations, the shared `MENU`, `execute`, cluster status, profile file access |
| `src/plan.rs` | What an action will do, shown before it runs, and the settings it uses; `Facts` read from the cluster for that |
| `src/config.rs` | `Config`: loading, validation, saving |
| `src/settings.rs` | `GROUPS`, the one description of all settings, drawn by both the TUI and the GUI; `Form`; addon descriptions |
| `src/session.rs` | State shared by the TUI and the GUI: one background action, its log, periodic status |
| `src/run.rs` | `Runner` streams the output of a command; `capture` returns it quietly |
| `src/root.rs` | Steps that need root |
| `src/storage.rs` | Storage classes: editable fields, templates, validation, applying |
| `src/longhorn.rs` | Longhorn: its release manifest with our settings put in, version checks, waiting until it is ready |
| `src/nodes.rs`, `images.rs`, `tools.rs`, `info.rs` | Nodes; images; versions of kubectl, minikube, helm, k9s and virtctl; live cluster details |
| `src/vm_image.rs` | Choosing the VM image; finding, downloading and verifying the patched one |
| `src/about.rs` | What the page About shows: links, the stars on GitHub; opening a page in the browser |
| `src/update.rs` | New versions of `mkctl` itself: finding, verifying, installing over a deb, an rpm or a single file |
| `src/assistant.rs` | The AI assistant: the conversation, which commands run at once, wait for the user or never run, the instructions for the model |
| `src/picture.rs` | Pictures for the assistant: reading, making them smaller, encoding |
| `src/ai.rs` | Models behind the assistant: Claude Code, Codex, the APIs of Anthropic and OpenAI; the lists of models they have |
| `src/github.rs` | Requests to the API of GitHub: the token from the settings, the limit and what to say about it |
| `src/offers.rs` | What a new cluster can be made of: published Kubernetes versions, and the VM image behind each choice |
| `src/ingress_dns.rs` | The DNS server in the cluster: manifest of the patched one, switching to the addon and back |
| `packaging/` | deb script, rpm spec, menu entry, logo: `icon.svg`, and `icon.png` made from it with `inkscape packaging/icon.svg -w 256 -h 256 -o packaging/icon.png` |
| `Docs/`, `Docs/uk/` | Documentation in English and Ukrainian, with the same file names. A test checks that both name every setting and command |
| `mkdocs.yml`, `mkdocs.uk.yml`, `packaging/site/` | The site, one build for each language: theme, landing page, and `pages.py`, which makes pages from sections of README.md and README.uk.md. Renaming a section there means changing `pages.py` |
| `CHANGELOG.md`, `packaging/changelog.sh` | Release notes, written from commit subjects by `make release` |
| `.cargo/config.toml` | Build settings: the image of the patched DNS, the repository with the releases and VM images |
| `.github/workflows/` | CI, the DNS image, release on a `v*` tag, GitHub Pages. They only call `make` targets |
| `minikube-iso/` | Patched VM images: `versions` to build, `features` added to each, `build.sh`, `test.sh`. A build takes hours |
| `build-ingress-dns/` | Source, tests and Dockerfile of the patched DNS image. `make dns-image-test` needs Docker |

## How to add things

- **Action:** a variant in `ops::Action`, its `title` and `icon`, a `confirmation` if it loses data, its steps and
  settings in `plan.rs` unless it only affects the cluster as a whole, a branch in `execute`, and a CLI command in
  `main.rs`. Add it to `MENU` to show it in the TUI and the GUI, unless a page of its own offers it.
- **Setting for `minikube start`:** only a line in `settings::GROUPS`. A key that is not a field of `Config` is stored in
  `flags` and passed as `--key=value`. Check the name in `minikube start --help`.
- **Other setting:** a field in `Config` with its default and validation, and a line in `GROUPS`.
- **Root step:** a variant of `RootCmd`, called through `ops::root_helper`. `Runner::run_root` asks for no password if `sudo` needs none. Validate its arguments again in `root.rs`.

## Rules

- Never pass values through a shell. Arguments are separate items for `Runner::run` or `capture`.
- Values that reach YAML, file names or root steps are validated first, see `config::is_dns_name`.
- Give `kubectl` an explicit `--context` and `minikube` an explicit `-p`. The current context may be another cluster.
- Never block the interface thread: slow work goes through `Session`, in a background thread.
- Keep the three interfaces equal in what they can do.
- A commit subject becomes a line of the release notes: write it for the user, starting with Add, Fix, Remove or Change. Prefix
  what users do not notice with `docs:`, `ci:`, `test:`, `style:` or `chore:`.
- In the Makefile each target has its own `.PHONY` line right above it, below the `##` line that `make help` shows. `##@`
  starts a group of that help. When a target of a release changes, update `Docs/releases.md`.
- Do not add a dependency for what the standard library or an existing one does.
- Interface text and comments are in English; only the documentation is translated. Comments explain why, not what.
- The application is for everyone: no paths, names or domains of one developer in code, defaults or documents. Show paths
  with `tools::short`.
- What `plan.rs` says must match what `ops.rs` does. Share the decision (`ops::addon_changes`, `storage::steps`) or change both.
- Update the pages in `Docs`, and README.md for what it mentions, when behavior changes. README.md is the overview. Every
  page has a Ukrainian translation, `Docs/uk` and README.uk.md: change both. Names of buttons and fields stay in English there.
- Pictures in `Docs/images` show a temporary cluster named `demo`. Never publish one with the data of a real cluster or host.

- The model of the assistant only proposes. `assistant::check` refuses, `assistant::reads` lists what runs without a question: add
  there only what cannot change, reveal or send anything, option by option. A new command of `mkctl` belongs into `check` and `prompt`.

## Things that are easy to get wrong

- `minikube node add` takes the VM size from the profile file, saves the profile with the addon records cleared, and sets
  2200 MB for the first added node. `nodes::add` writes the wanted size before and restores the rest after, also when
  adding fails.
- After that, the memory in the profile may not be that of the primary VM. Use `ops::primary_size`.
- Every `minikube start` without `--iso-url` writes the standard image into the profile, and new nodes start from what is there.
  The image a VM really has is in its machine file. `ops::start` and `nodes::add` take it from `vm_image::of_cluster`.
- `minikube status -o json` prints `null` for the whole cluster if one node is broken, an object for one node and an array
  for several. `ops::vm_status` handles all of these.
- `minikube node delete` fails for a node that never joined Kubernetes. `nodes::remove` registers it first.
- `provisioner`, `parameters`, `reclaimPolicy` and `volumeBindingMode` of a StorageClass cannot be changed in place.
  `storage::apply` deletes and creates such a class again, and deletes only classes with its own label.
- The root of a minikube VM is in memory; `/data` is on the disk. `storage::move_to_disk` moves the volumes of two addons there.
  minikube applies its addon manifests again on every start: fields they contain are reset, fields added next to them stay. So
  patch an addon only by adding, such as an init container or `args` where the manifest has none.
- The `default-storageclass` addon makes `standard` the only default class on every `minikube start`.
- Any change in `build-ingress-dns` or of the pod in `src/ingress_dns.rs` needs a new tag in `.cargo/config.toml`: published
  tags are never overwritten, and a pod is replaced only when its image differs.
- Any change in `minikube-iso/features` needs a higher revision in `minikube-iso/versions`: published images are never overwritten.
  Kconfig drops unknown options silently, so `build.sh` checks that every line arrived in the final configuration.
- The DNS pod is not managed by a controller. If its node is deleted, its record stays for minutes and has to be
  deleted by force before the pod is applied again. Its address changes.
- The patched DNS pod and the `ingress-dns` addon use the same pod name, so only one can run. `ingress_dns::run` switches
  between them and keeps the addon off for the patched one, or minikube would bring its own back on the next start.
- `minikube start` with other settings changes an existing cluster in place, so `deploy` refuses an existing profile.
- The number in the name of the standard VM image can differ from the version of minikube, so `offers.rs` reads it from `minikube start --help`.
- Files of a release are found by the ends of their names in `update.rs`. Installed copies cannot be changed: keep the names.
- The conversations of the assistant are kept in `~/.local/state/mkctl`, but only after `Assistant::restore`, which the window, the text
  interface and `ask --continue` call. `Session::new` does not, so that tests never touch the conversation of the user.
- An answer of a model arrives in pieces of JSON. `ai::written` reads the message out of the unfinished text only to show it; commands
  are taken from the complete answer alone.
- The cache of a provider works only while a request begins exactly like the one before. Only add to the end of a conversation, and put
  nothing that changes, such as a time or a temporary folder, before it. Claude Code cuts a line break off the end of the last block, so
  `ai::transcript` puts it at the beginning of the next one. Check with the tokens that `mkctl ask` prints.
- After an update the running program is still the old one, and its own path ends in ` (deleted)`. Use `update::exe`.
- Ask `api.github.com` only through `github::get`: it adds the token and explains a used up limit. Never print the token.
- `PATH` of a program started from a menu can differ from the one in a terminal.
- Icons of buttons are characters of the fonts bundled with egui, which have only some. A test in `gui.rs` finds missing ones.
- eframe is built without its library for links. `Gui::ui` takes the clicked ones and opens them with `Session::browse`.
- eframe and egui 0.38 differ from most examples online: `App::logic` and `App::ui`, and panels are shown inside a `Ui`.
  Check the documentation of the version in `Cargo.toml`.
