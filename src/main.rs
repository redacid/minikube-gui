mod about;
mod ai;
mod assistant;
mod config;
mod github;
mod gui;
mod images;
mod info;
mod ingress_dns;
mod longhorn;
mod nodes;
mod offers;
mod ops;
mod picture;
mod plan;
mod root;
mod run;
mod session;
mod settings;
mod storage;
mod tools;
mod tui;
mod update;
mod vm_image;

use anyhow::{Context, Result, bail, anyhow};
use clap::{Parser, Subcommand};
use assistant::{Assistant, Item, State};
use config::Config;
use ops::Action;
use run::Runner;
use std::io::{IsTerminal, Write};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use tools::Tool;
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

/// Manage a local minikube cluster from the command line, a text UI or a window.
#[derive(Parser)]
#[command(version, arg_required_else_help = true)]
struct Cli {
    /// Config file [default: ~/.config/mkctl/config.toml]
    #[arg(short, long, global = true)]
    config: Option<PathBuf>,
    /// Do not ask for confirmation
    #[arg(short, long, global = true)]
    yes: bool,
    /// Ask for the password in a window
    #[arg(long, global = true, hide = true)]
    pkexec: bool,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Open the text interface
    Tui,
    /// Open the graphical interface
    Gui {
        /// Start on the settings page
        #[arg(long)]
        settings: bool,
        /// Start on the images page
        #[arg(long, conflicts_with = "settings")]
        images: bool,
        /// Start on the nodes page
        #[arg(long, conflicts_with_all = ["settings", "images"])]
        nodes: bool,
        /// Start on the page with versions of kubectl, minikube, helm and others
        #[arg(long, conflicts_with_all = ["settings", "images", "nodes"])]
        tools: bool,
        /// Start on the page of the assistant
        #[arg(long, conflicts_with_all = ["settings", "images", "nodes", "tools"])]
        assistant: bool,
        /// Start on the page about mkctl
        #[arg(long, conflicts_with_all = ["settings", "images", "nodes", "tools", "assistant"])]
        about: bool,
    },
    /// Ask the AI assistant, or let it change something: it shows every change first
    Ask {
        /// The request; without it a conversation is started
        text: Vec<String>,
        /// List the models of the chosen provider, for ai_model in the settings
        #[arg(long, conflicts_with = "text")]
        models: bool,
        /// Add a picture to the request, can be repeated
        #[arg(long, value_name = "FILE")]
        image: Vec<PathBuf>,
        /// Go on with a conversation of the window and the text interface, the last one if there is no ID, and keep it
        #[arg(long = "continue", value_name = "ID", num_args = 0..=1, require_equals = true, default_missing_value = "")]
        go_on: Option<String>,
        /// List the conversations with their IDs
        #[arg(long, exclusive = true)]
        list: bool,
        /// Give a conversation another name
        #[arg(long, num_args = 2, value_names = ["ID", "NAME"], exclusive = true)]
        rename: Option<Vec<String>>,
        /// Delete a conversation
        #[arg(long, value_name = "ID", exclusive = true)]
        delete: Option<String>,
    },
    /// Show cluster state and differences from the config
    Status,
    /// Print the effective config
    Config,
    /// Create the cluster and set up addons, storage, metrics and DNS
    Deploy {
        /// "standard", "patched" for Longhorn and KubeVirt, or a file or address of your own [default: vm_image from the settings]
        #[arg(long, value_name = "IMAGE")]
        vm_image: Option<String>,
    },
    /// Start a stopped cluster
    Start,
    /// Stop the cluster
    Stop,
    /// Delete the cluster and its data
    Destroy,
    /// Open a shell in the control plane VM
    Shell,
    /// Add or remove nodes
    #[command(subcommand)]
    Node(NodeCmd),
    /// Enable the selected addons and the chosen ingress DNS, disable the rest
    Addons {
        /// Only list the addons minikube offers
        #[arg(long)]
        list: bool,
    },
    /// List, pull, load and delete images in the cluster
    #[command(subcommand)]
    Image(ImageCmd),
    /// Apply the storage classes selected in the settings, delete deselected ones added before
    Storage {
        /// Only show the classes from the settings and the ones in the cluster
        #[arg(long)]
        list: bool,
        /// Only print templates to paste into the settings file
        #[arg(long, conflicts_with = "list")]
        templates: bool,
    },
    /// Install Longhorn with the settings, or apply them to an installed one
    Longhorn,
    /// Install metrics-server
    Metrics,
    /// Point host DNS at the cluster, or undo it
    #[command(subcommand)]
    Dns(DnsCmd),
    /// Create a cluster-admin service account and save its token
    Token,
    /// Query the API server with the saved token
    ApiCheck,
    /// Grow the VM disk (kvm2, single node); restarts the cluster
    DiskExtend {
        /// Target size in GiB [default: disk_gb from the config]
        #[arg(long)]
        size_gb: Option<u64>,
        #[arg(long)]
        no_backup: bool,
    },
    /// Show the version of mkctl, its documentation, source code and stars on GitHub
    About,
    /// Show the Kubernetes versions to choose from and the VM image a new cluster gets
    Versions,
    /// Install kubectl, minikube, helm, k9s or virtctl; the first two if none is named
    Install {
        /// Version such as 1.37.3, or "latest" [default: the cluster version from the settings]
        #[arg(long, value_name = "VERSION")]
        kubectl: Option<String>,
        /// Version such as 1.38.1, or "latest" [default: latest]
        #[arg(long, value_name = "VERSION")]
        minikube: Option<String>,
        /// Version such as 4.3.3, or "latest"
        #[arg(long, value_name = "VERSION")]
        helm: Option<String>,
        /// Version such as 0.60.0, or "latest"
        #[arg(long, value_name = "VERSION")]
        k9s: Option<String>,
        /// Version such as 1.10.0, or "latest"; take the one of your KubeVirt
        #[arg(long, value_name = "VERSION")]
        virtctl: Option<String>,
        /// Folder to install into [default: install_dir from the settings]
        #[arg(long)]
        dir: Option<String>,
        /// Only show the installed copies and the versions to choose from
        #[arg(long, conflicts_with_all = ["kubectl", "minikube", "helm", "k9s", "virtctl"])]
        list: bool,
    },
    /// Install the newest version of mkctl itself
    Update {
        /// Only say whether there is a new version
        #[arg(long)]
        check: bool,
    },
    #[command(subcommand, hide = true)]
    Root(root::RootCmd),
}

#[derive(Subcommand)]
enum NodeCmd {
    /// List nodes with their resources
    List,
    /// Add nodes
    Add {
        #[arg(long, default_value_t = 1)]
        count: u32,
        /// Add control planes; only for clusters created as highly available
        #[arg(long)]
        control_plane: bool,
        #[arg(long, default_value_t = 4)]
        cpus: u32,
        /// Memory of each node in MB
        #[arg(long, default_value_t = 4096)]
        memory_mb: u64,
    },
    /// Delete any added node, by the name `node list` shows
    Remove { name: String },
}

#[derive(Subcommand)]
enum ImageCmd {
    /// List images in the cluster and whether they are used
    List,
    /// Pull an image from a registry into the cluster
    Pull { image: String },
    /// Copy images from the local Docker into the cluster
    Load {
        #[arg(required = true)]
        images: Vec<String>,
    },
    /// Load an archive made with `docker save`
    LoadArchive { file: PathBuf },
    /// Delete images by name; ones in use are refused
    Remove {
        #[arg(required = true)]
        images: Vec<String>,
    },
    /// Delete the images no pod or workload uses
    Prune,
}

#[derive(Subcommand)]
enum DnsCmd {
    /// Resolve the configured domains through the cluster
    Setup,
    /// Go back to systemd-resolved
    Restore,
}

fn main() {
    if let Err(e) = run(Cli::parse()) {
        eprintln!("ERROR: {e:#}");
        std::process::exit(1);
    }
}

fn run(cli: Cli) -> Result<()> {
    let runner = Runner { sink: Arc::new(|line| println!("{line}")), elevate: if cli.pkexec { "pkexec" } else { "sudo" } };
    let mut install_dir = None;
    let mut image = None;
    let action = match cli.cmd {
        Cmd::Root(cmd) => return root::execute(cmd, &runner),
        Cmd::Tui => return tui::run(cli.config),
        Cmd::Gui { settings, images, nodes, tools, assistant, about } => {
            let page = match (settings, images, nodes, tools) {
                (true, ..) => gui::Page::Settings,
                (_, true, ..) => gui::Page::Images,
                (.., true, _) => gui::Page::Nodes,
                (.., true) => gui::Page::Tools,
                _ if assistant => gui::Page::Assistant,
                _ if about => gui::Page::About,
                _ => gui::Page::Cluster,
            };
            return gui::run(cli.config, page);
        },
        Cmd::Ask { models: true, .. } => {
            for model in ai::models(&Config::load(cli.config.as_deref())?)? {
                println!("{}", model.line());
            }
            return Ok(());
        }
        Cmd::Ask { list: true, .. } => {
            for talk in kept(cli.config, runner.elevate).talks {
                println!("{}  {:<12} {}", talk.id, talk.age(), talk.title);
            }
            return Ok(());
        }
        Cmd::Ask { rename: Some(words), .. } => return kept(cli.config, runner.elevate).rename(&words[0], &words[1]),
        Cmd::Ask { delete: Some(id), .. } => {
            let mut assistant = kept(cli.config, runner.elevate);
            let talk = assistant.talks.iter().find(|t| t.id == id).with_context(|| format!("there is no conversation {id}"))?;
            if !cli.yes {
                confirm(&format!("Delete the conversation \"{}\" with its pictures?", talk.title))?;
            }
            return assistant.remove(&id);
        }
        Cmd::Ask { text, image, go_on, .. } => return ask(cli.config, &text.join(" "), &image, go_on, runner.elevate),
        Cmd::Status => return print_status(&Config::load(cli.config.as_deref())?),
        Cmd::Config => {
            let mut cfg = Config::load(cli.config.as_deref())?;
            for secret in [&mut cfg.github_token, &mut cfg.ai_key].into_iter().filter(|s| !s.is_empty()) {
                *secret = "hidden".into();
            }
            print!("{}", toml::to_string(&cfg)?);
            return Ok(());
        }
        Cmd::Shell => {
            let cfg = Config::load(cli.config.as_deref())?;
            return Err(Command::new("minikube").args(["-p", &cfg.profile, "ssh"]).exec().into());
        }
        Cmd::Deploy { vm_image } => {
            image = vm_image;
            Action::Deploy
        }
        Cmd::Start => Action::Start,
        Cmd::Stop => Action::Stop,
        Cmd::Destroy => Action::Destroy,
        Cmd::Node(NodeCmd::List) => {
            let status = ops::status(&Config::load(cli.config.as_deref())?);
            for w in &status.warnings {
                eprintln!("WARNING: {w}");
            }
            for n in &status.nodes {
                println!("{}  {}, {}, {}", n.name, n.state(), n.role(), n.ip);
                for (label, value, share) in n.meters() {
                    println!("  {label:<10}{value} ({:.0}%)", share * 100.0);
                }
                println!("  {:<10}{}", "Requests", n.requests());
                for (label, value) in &n.facts {
                    println!("  {label:<10}{value}");
                }
            }
            return Ok(());
        }
        Cmd::Node(NodeCmd::Add { count, control_plane, cpus, memory_mb }) => {
            Action::NodeAdd(nodes::NewNodes { count, control_plane, cpus, memory_mb })
        }
        Cmd::Node(NodeCmd::Remove { name }) => Action::NodeRemove(name),
        Cmd::Addons { list: true } => {
            let cfg = Config::load(cli.config.as_deref())?;
            for (name, on) in ops::addon_list(&cfg)? {
                let selected = if cfg.addons.contains(&name) { "[x]" } else { "[ ]" };
                let hint = settings::addon_hint(&name).unwrap_or_default();
                println!("{selected} {name:<28} {:<10} {hint}", if on { "(enabled)" } else { "" });
            }
            return Ok(());
        }
        Cmd::Addons { list: false } => Action::Addons,
        Cmd::Image(ImageCmd::List) => {
            for i in images::cluster_images(&Config::load(cli.config.as_deref())?)? {
                let state = if i.used { "used" } else { "unused" };
                println!("{state:<8}{:>10}  {}", images::human_size(i.size), i.name());
            }
            return Ok(());
        }
        Cmd::Image(ImageCmd::Pull { image }) => Action::ImagePull(image),
        Cmd::Image(ImageCmd::Load { images }) => Action::ImageLoad(images),
        Cmd::Image(ImageCmd::LoadArchive { file }) => Action::ImageLoadArchive(file),
        Cmd::Image(ImageCmd::Remove { images }) => {
            let mut list = images::cluster_images(&Config::load(cli.config.as_deref())?)?;
            for name in &images {
                anyhow::ensure!(list.iter().any(|i| i.matches(name)), "no image {name:?} in the cluster");
            }
            list.retain(|i| images.iter().any(|name| i.matches(name)));
            Action::ImageRemove(list)
        }
        Cmd::Image(ImageCmd::Prune) => {
            let mut list = images::cluster_images(&Config::load(cli.config.as_deref())?)?;
            list.retain(|i| !i.used);
            if list.is_empty() {
                println!("No unused images");
                return Ok(());
            }
            Action::ImageRemove(list)
        }
        Cmd::Storage { list: true, .. } => return print_storage(&Config::load(cli.config.as_deref())?),
        Cmd::Storage { templates: true, .. } => {
            for (i, title) in storage::TEMPLATES.iter().enumerate() {
                println!("# {title}\n[[storage_classes]]\n{}", toml::to_string(&storage::template(i))?);
            }
            return Ok(());
        }
        Cmd::Storage { .. } => Action::StorageClasses,
        Cmd::Longhorn => Action::Longhorn,
        Cmd::Metrics => Action::MetricsServer,
        Cmd::Dns(DnsCmd::Setup) => Action::DnsSetup,
        Cmd::Dns(DnsCmd::Restore) => Action::DnsRestore,
        Cmd::Token => Action::ServiceAccount,
        Cmd::ApiCheck => Action::ApiCheck,
        Cmd::DiskExtend { size_gb, no_backup } => Action::DiskExtend { size_gb, backup: !no_backup },
        Cmd::About => {
            // Only for the token.
            let _ = Config::load(cli.config.as_deref());
            println!("mkctl {}, license {}\n{}\n", update::CURRENT, about::LICENSE, about::TEXT);
            println!("Documentation: {}\nSource code:   {}", about::docs(), about::SOURCE);
            match about::stars() {
                Ok(stars) => println!("Stars:         {stars}. Add yours on the page with the source code"),
                Err(e) => eprintln!("WARNING: cannot read the number of stars: {e:#}"),
            }
            return Ok(());
        }
        Cmd::Versions => return print_versions(&Config::load(cli.config.as_deref())?),
        Cmd::Install { list: true, .. } => return print_tools(&Config::load(cli.config.as_deref())?),
        Cmd::Update { check } => {
            // Only for the token: broken settings must not stop an update that may repair them.
            let _ = Config::load(cli.config.as_deref());
            let Some(new) = update::check()? else {
                println!("mkctl {} is the newest version", update::CURRENT);
                return Ok(());
            };
            println!("mkctl {} is available, this is {}. Changes: {}", new.version, update::CURRENT, new.page);
            if check {
                return Ok(());
            }
            Action::Update(new)
        }
        Cmd::Install { kubectl, minikube, helm, k9s, virtctl, dir, .. } => {
            install_dir = dir;
            let versions = tools::TOOLS.into_iter().zip([kubectl, minikube, helm, k9s, virtctl]);
            let mut wanted: Vec<_> = versions.filter_map(|(tool, version)| Some((tool, version?))).collect();
            if wanted.is_empty() {
                let cluster = Config::load(cli.config.as_deref())?.kubernetes_version;
                wanted = vec![(Tool::Kubectl, cluster), (Tool::Minikube, "latest".into())];
            }
            Action::InstallTools(wanted)
        }
    };
    let mut cfg = Config::load(cli.config.as_deref())?;
    if let Some(dir) = install_dir {
        cfg.install_dir = dir;
        cfg.validate()?;
    }
    if let Some(image) = image {
        vm_image::set(&mut cfg, &image)?;
    }
    let planned = plan::settings_of(&action).is_some();
    if planned {
        let plan = plan::plan(&action, &cfg, &plan::Facts::read(&action, &cfg)?);
        println!("{}:", action.title());
        plan.steps.iter().enumerate().for_each(|(i, s)| println!("  {}. {s}", i + 1));
        plan.warnings.iter().for_each(|w| println!("  ! {w}"));
    }
    // Scripts are only stopped by what loses data, a person can still say no to the rest.
    let ask = planned && action != Action::ApiCheck && std::io::stdin().is_terminal();
    let question = action.confirmation(&cfg).or_else(|| ask.then(|| "Continue?".into()));
    if let Some(question) = question.filter(|_| !cli.yes) {
        confirm(&question)?;
    }
    ops::execute(action, &cfg, &runner)
}

/// A conversation in the terminal. `--yes` does not count here: nobody has seen yet what would be agreed to.
fn ask(config: Option<PathBuf>, text: &str, images: &[PathBuf], go_on: Option<String>, elevate: &'static str) -> Result<()> {
    let cfg = Config::load(config.as_deref())?;
    let terminal = std::io::stdin().is_terminal();
    println!("{} gets what you write, your pictures and what the commands print.", ai::name(&cfg));
    let mut assistant = Assistant::new(config, elevate);
    if let Some(id) = go_on {
        assistant.restore();
        if !id.is_empty() {
            assistant.open(&id)?;
        }
        for item in &assistant.items {
            match item {
                Item::User(text) => println!("\n> {text}"),
                Item::Picture(n) => println!("> [{}]", picture_name(&assistant, *n)),
                Item::Model(text) | Item::Error(text) => println!("\n{text}"),
                Item::Command { call, state, .. } => println!("\n$ {}\n  {}", call.line(), if *state == State::Done { "done" } else { "not done" }),
            }
        }
    }
    let mut text = text.to_string();
    let once = !text.is_empty() || !images.is_empty();
    assistant.attached = images.iter().map(|i| picture::Picture::load(&tools::expand(&i.to_string_lossy()))).collect::<Result<_>>()?;
    loop {
        if !once {
            print!("\n> ");
            std::io::stdout().flush()?;
            text.clear();
            if std::io::stdin().read_line(&mut text)? == 0 {
                return Ok(());
            }
        }
        assistant.send(&text);
        let failed = follow(&mut assistant, terminal)?;
        let used = assistant.usage.text();
        if !used.is_empty() {
            eprintln!("\n{used}");
        }
        if once {
            return if failed { Err(anyhow!("the assistant did not finish")) } else { Ok(()) };
        }
    }
}

/// With the conversations of the window and the text interface.
fn kept(config: Option<PathBuf>, elevate: &'static str) -> Assistant {
    let mut assistant = Assistant::new(config, elevate);
    assistant.restore();
    assistant
}

fn picture_name(assistant: &Assistant, n: usize) -> &str {
    assistant.pictures.get(n).map_or("picture", |(_, p)| &p.name)
}

/// Prints what is new, or all of it if the model began again.
fn print_rest(shown: &mut String, text: &str) -> Result<()> {
    match text.strip_prefix(shown.as_str()).filter(|_| !shown.is_empty()) {
        Some(rest) => print!("{rest}"),
        None => print!("\n{text}"),
    }
    std::io::stdout().flush()?;
    *shown = text.into();
    Ok(())
}

/// Prints what happens until the answer is complete. Returns whether it ended with an error.
fn follow(assistant: &mut Assistant, terminal: bool) -> Result<bool> {
    // The first item is the request, which is on the screen already.
    let mut next = assistant.items.len();
    let mut announced = false;
    // What is on the screen of the message that is being written.
    let mut shown = String::new();
    loop {
        assistant.poll();
        let draft = assistant.draft.trim();
        if terminal && !draft.is_empty() {
            print_rest(&mut shown, draft)?;
        }
        while let Some(item) = assistant.items.get(next) {
            match item {
                Item::User(_) | Item::Picture(_) => {}
                Item::Model(text) => {
                    print_rest(&mut shown, text)?;
                    println!();
                    shown.clear();
                }
                Item::Error(text) => {
                    if !std::mem::take(&mut shown).is_empty() {
                        println!();
                    }
                    eprintln!("ERROR: {text}");
                }
                Item::Command { call, state, output } => {
                    if !announced {
                        println!("\n$ {}\n  {}", call.line(), call.why);
                        announced = true;
                    }
                    match state {
                        State::Waiting | State::Running => break,
                        State::Asking => {
                            call.input.lines().for_each(|l| println!("  | {l}"));
                            if call.program == "settings" {
                                let cfg = Config::load(assistant.config_path())?;
                                assistant::setting_changes(call, cfg).iter().for_each(|c| println!("  | {c}"));
                            }
                            let warning = if call.is_dangerous() { "This deletes or replaces something. " } else { "" };
                            if terminal && confirm(&format!("{warning}Run it?")).is_ok() {
                                assistant.approve();
                            } else {
                                assistant.refuse();
                            }
                            break;
                        }
                        State::Done => println!("  done"),
                        State::Failed => println!("  failed: {}", output.trim_end()),
                        State::Refused => println!("  not run"),
                    }
                    announced = false;
                }
            }
            next += 1;
        }
        if !assistant.busy() && next >= assistant.items.len() {
            return Ok(matches!(assistant.items.last(), Some(Item::Error(_))));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn confirm(question: &str) -> Result<()> {
    if !std::io::stdin().is_terminal() {
        bail!("{question} Pass --yes to confirm.");
    }
    print!("{question} [y/N] ");
    std::io::stdout().flush()?;
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer)?;
    if !answer.trim().eq_ignore_ascii_case("y") {
        bail!("cancelled");
    }
    Ok(())
}

fn print_storage(cfg: &Config) -> Result<()> {
    let live = storage::live(cfg);
    let in_cluster = |name: &str| live.iter().flatten().any(|l| storage::name_of(l) == name);
    for c in &cfg.storage_classes {
        let selected = if c.enabled { "[x]" } else { "[ ]" };
        let state = if in_cluster(&c.name) { "(in cluster)" } else { "" };
        println!("{selected} {:<24} {state:<13} {}{}", c.name, c.provisioner, if c.default { ", default" } else { "" });
    }
    for l in live.iter().flatten().filter(|l| !cfg.storage_classes.iter().any(|c| c.name == storage::name_of(l))) {
        println!("    {:<24} (in cluster)  {}, not in the settings", storage::name_of(l), l["provisioner"].as_str().unwrap_or_default());
    }
    if let Err(e) = live {
        eprintln!("WARNING: cannot read the classes in the cluster: {e:#}");
    }
    Ok(())
}

/// One line per minor version.
fn print_by_minor(versions: &[String]) {
    let mut minor = "";
    for version in versions {
        let this = version.rsplit_once('.').map_or(version.as_str(), |(m, _)| m);
        print!("{}{version}", if this == minor { " " } else { "\n    " });
        minor = this;
    }
    println!("\n");
}

fn print_versions(cfg: &Config) -> Result<()> {
    let offers = offers::Offers::read();
    let form = settings::Form::new(cfg.clone());
    let say = |label: &str, value: &str, key| {
        println!("{label}: {value}");
        if let Some(note) = offers.note(key, &form.values) {
            println!("  {}{}", if note.warning { "WARNING: " } else { "" }, note.text);
        }
    };
    say("VM image", &cfg.vm_image, "vm_image");
    say("Kubernetes", &cfg.kubernetes_version, "kubernetes_version");
    println!("Versions to choose from:");
    print_by_minor(offers.kubernetes.as_ref().map_err(|e| anyhow!("cannot list versions: {e}"))?);
    Ok(())
}

fn print_tools(cfg: &Config) -> Result<()> {
    for info in tools::read(cfg) {
        println!("{}: {}", info.tool.name(), info.tool.about());
        for (path, version) in &info.copies {
            println!("  {version:<12}{}", tools::short(path));
        }
        if info.copies.is_empty() {
            println!("  not installed");
        }
        print_by_minor(info.available.as_ref().map_err(|e| anyhow!("cannot list versions: {e}"))?);
    }
    if let Some((note, _)) = github::limit_note() {
        println!("{note}\n");
    }
    println!("Folders searched for commands, the first match is used:");
    let dirs = tools::search_dirs();
    for (i, d) in dirs.iter().enumerate() {
        println!("  {:>2}. {}  ({})", i + 1, tools::short(&d.path), d.note());
    }
    println!("New versions go to {}", cfg.install_dir);
    for warning in tools::dir_warnings(&dirs, &cfg.install_dir) {
        println!("WARNING: {warning}");
    }
    Ok(())
}

fn print_status(cfg: &Config) -> Result<()> {
    let status = ops::status(cfg);
    for (name, value) in status.rows {
        println!("{name:<12}{value}");
    }
    for section in status.sections {
        println!("\n{}", section.title);
        let width = section.rows.iter().map(|r| r.name.len()).max().unwrap_or(0) + 2;
        for r in section.rows {
            println!("  {:<width$}{}", r.name, r.value);
        }
    }
    for w in status.warnings {
        println!("WARNING: {w}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn cli_definition_is_consistent() {
        <super::Cli as clap::CommandFactory>::command().debug_assert();
    }

    /// Every setting, command and option is described, in both languages.
    #[test]
    fn documentation_is_complete() {
        fn names(cmd: &clap::Command, path: &str, out: &mut Vec<String>) {
            for sub in cmd.get_subcommands().filter(|c| !c.is_hide_set()) {
                let path = format!("{path} {}", sub.get_name());
                if !sub.has_subcommands() {
                    out.push(format!("`{path}"));
                }
                out.extend(sub.get_arguments().filter_map(|a| a.get_long()).map(|a| format!("--{a}")));
                names(sub, &path, out);
            }
        }
        let mut commands = vec![];
        names(&<super::Cli as clap::CommandFactory>::command(), "mkctl", &mut commands);
        let config = serde_json::to_value(super::Config::default()).unwrap();
        let fields = super::settings::GROUPS.iter().flat_map(|g| g.fields).map(|f| f.key);
        let settings: Vec<_> =
            fields.map(|key| if config.get(key).is_some() { format!("`{key}`") } else { format!("`flags.{key}`") }).collect();
        for dir in ["Docs", "Docs/uk"] {
            for (page, names) in [("commands.md", &commands), ("settings.md", &settings)] {
                let path = format!("{}/{dir}/{page}", env!("CARGO_MANIFEST_DIR"));
                let text = std::fs::read_to_string(&path).unwrap();
                let missing: Vec<_> = names.iter().filter(|n| !text.contains(n.as_str())).collect();
                assert!(missing.is_empty(), "{dir}/{page} does not mention {missing:?}");
            }
        }
    }
}
