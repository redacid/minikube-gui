//! Steps that need root. Reached only through the hidden `mkctl root ...` subcommand.
use crate::config::is_dns_name;
use crate::ops::DNSMASQ_DIR;
use crate::run::{Runner, capture};
use anyhow::{Context, Result, bail, ensure};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::Path;
use std::process::Command;
use std::time::Duration;

pub const NM_CONF: &str = "/etc/NetworkManager/conf.d/dnsmasq.conf";
pub const RESOLV: &str = "/etc/resolv.conf";
pub const RESOLV_BACKUP: &str = "/etc/resolv.conf.mkctl.bak";
/// Address NetworkManager always gives its own dnsmasq.
pub const DNSMASQ_IP: Ipv4Addr = Ipv4Addr::new(127, 0, 1, 1);

#[derive(clap::Subcommand)]
pub enum RootCmd {
    DnsApply { ip: Ipv4Addr, domains: Vec<String> },
    DnsRestore { domains: Vec<String> },
    DiskGrow { disk: String, size_gb: u64, #[arg(long)] backup: bool },
}

pub fn execute(cmd: RootCmd, r: &Runner) -> Result<()> {
    match cmd {
        RootCmd::DnsApply { ip, domains } => dns_apply(r, ip, &domains),
        RootCmd::DnsRestore { domains } => dns_restore(r, &domains),
        RootCmd::DiskGrow { disk, size_gb, backup } => disk_grow(r, &disk, size_gb, backup),
    }
}

fn domain_files(domains: &[String]) -> Result<Vec<(String, String)>> {
    domains
        .iter()
        .map(|d| {
            ensure!(is_dns_name(d), "invalid domain {d:?}");
            Ok((d.clone(), format!("{DNSMASQ_DIR}/{d}.conf")))
        })
        .collect()
}

fn replace_resolv_conf(text: &str) -> Result<()> {
    // Rename replaces a symlink itself and never leaves the host without the file.
    let tmp = format!("{RESOLV}.mkctl.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, RESOLV).context("replacing /etc/resolv.conf")
}

/// Order matters: the current resolver is only switched off once dnsmasq answers.
fn dns_apply(r: &Runner, ip: Ipv4Addr, domains: &[String]) -> Result<()> {
    let files = domain_files(domains)?;
    let found = ["/usr/sbin", "/usr/bin", "/usr/local/sbin"].iter().any(|d| Path::new(d).join("dnsmasq").exists());
    ensure!(found, "dnsmasq is missing: install the package dnsmasq-base (Debian, Ubuntu) or dnsmasq");
    std::fs::create_dir_all(DNSMASQ_DIR)?;
    for (domain, file) in files {
        std::fs::write(&file, format!("server=/.{domain}/{ip}\n"))?;
        r.log(format!(".{domain} -> {ip}"));
    }
    let new_conf = !Path::new(NM_CONF).exists();
    std::fs::write(NM_CONF, "[main]\ndns=dnsmasq\n")?;
    let restarted = r.run("systemctl", &["restart", "NetworkManager.service"]);
    if restarted.is_err() || !dnsmasq_ready() {
        if new_conf {
            std::fs::remove_file(NM_CONF)?;
            r.run("systemctl", &["restart", "NetworkManager.service"])?;
        }
        bail!("NetworkManager did not start dnsmasq on {DNSMASQ_IP}; resolv.conf was not changed");
    }
    if !Path::new(RESOLV_BACKUP).exists() && Path::new(RESOLV).exists() {
        std::fs::copy(RESOLV, RESOLV_BACKUP)?;
    }
    replace_resolv_conf(&format!("nameserver {DNSMASQ_IP}\n"))?;
    if resolved_installed() {
        r.run("systemctl", &["disable", "--now", "systemd-resolved.service"])?;
    }
    Ok(())
}

fn dnsmasq_ready() -> bool {
    let addr = SocketAddr::from((DNSMASQ_IP, 53));
    (0..20).any(|_| {
        std::thread::sleep(Duration::from_millis(500));
        TcpStream::connect_timeout(&addr, Duration::from_millis(500)).is_ok()
    })
}

fn resolved_installed() -> bool {
    capture("systemctl", &["cat", "systemd-resolved.service"]).is_ok()
}

fn dns_restore(r: &Runner, domains: &[String]) -> Result<()> {
    ensure!(
        resolved_installed(),
        "systemd-resolved is not installed; restore {RESOLV} from {RESOLV_BACKUP} by hand"
    );
    let files = domain_files(domains)?.into_iter().map(|(_, f)| f);
    for file in files.chain([NM_CONF.to_string()]) {
        match std::fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e).context(file),
            _ => {}
        }
    }
    r.run("systemctl", &["enable", "--now", "systemd-resolved.service"])?;
    let tmp = format!("{RESOLV}.mkctl.tmp");
    let _ = std::fs::remove_file(&tmp);
    std::os::unix::fs::symlink("../run/systemd/resolve/stub-resolv.conf", &tmp)?;
    std::fs::rename(&tmp, RESOLV)?;
    r.run("systemctl", &["restart", "NetworkManager.service"])
}

fn disk_grow(r: &Runner, disk: &str, size_gb: u64, backup: bool) -> Result<()> {
    let size = size_gb.checked_mul(1 << 30).context("size is too large")?;
    let file = std::fs::OpenOptions::new().write(true).open(disk).with_context(|| format!("opening {disk}"))?;
    ensure!(size > file.metadata()?.len(), "the disk can only grow");
    if backup {
        r.run("cp", &["--sparse=always", disk, &format!("{disk}.bak")])?;
    }
    file.set_len(size)?;
    drop(file);
    let dev = capture("losetup", &["-fP", "--show", disk])?;
    let result = grow_partition(r, &dev);
    let detached = r.run("losetup", &["-d", &dev]);
    result.and(detached)
}

fn grow_partition(r: &Runner, dev: &str) -> Result<()> {
    let part = format!("{dev}p1");
    r.run("growpart", &[dev, "1"])?;
    r.log(format!("$ e2fsck -f -p {part}"));
    // Exit code 1 means errors were found and fixed.
    let fsck = Command::new("e2fsck").args(["-f", "-p", &part]).output()?;
    r.log(String::from_utf8_lossy(&fsck.stdout).trim());
    ensure!(matches!(fsck.status.code(), Some(0 | 1)), "e2fsck failed ({})", fsck.status);
    r.run("resize2fs", &[&part])
}
